//! What the user filled in on the pages of plugins, and what the plugins get of it.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use url::Url;
use zeroize::Zeroizing;

use crate::host::web::Access;
use crate::manifest::{HostPattern, Language, Manifest, Setting, SettingKind};

/// Why a value was not taken.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SettingError {
    #[error("the plugin has no setting {0:?}")]
    Unknown(String),

    #[error("the setting {0:?} is a button and has no value")]
    Button(String),

    #[error("the setting {0:?} takes another kind of value")]
    WrongType(String),

    #[error("the setting {0:?} has no such option")]
    NotAnOption(String),

    #[error("the setting {0:?} must be an http or https address")]
    NotAnAddress(String),
}

/// A value of a setting. `Debug` hides every text: it may be a secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum SettingValue {
    Toggle(bool),

    /// A text, a secret, an address or the id of an option.
    Text(Zeroizing<String>),
}

/// The values of one plugin by the key of the setting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Settings(BTreeMap<String, SettingValue>);

/// Everything a running plugin is told about its settings.
#[derive(PartialEq, Eq)]
pub(super) struct Configuration {
    pub(super) access: Access,

    pub(super) secrets: Vec<Zeroizing<String>>,

    /// Language and settings, as `Runner::configure` takes them.
    pub(super) json: Zeroizing<String>,
}

#[derive(Serialize)]
struct Told<'settings> {
    language: &'static str,
    settings: &'settings Settings,
}

impl SettingValue {
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Toggle(_) => None,
        }
    }

    #[must_use]
    pub fn as_toggle(&self) -> Option<bool> {
        match self {
            Self::Toggle(is_on) => Some(*is_on),
            Self::Text(_) => None,
        }
    }

    fn trimmed(self) -> Self {
        match self {
            Self::Text(text) => text.trim().into(),
            Self::Toggle(_) => self,
        }
    }
}

impl fmt::Debug for SettingValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Toggle(is_on) => formatter.debug_tuple("Toggle").field(is_on).finish(),
            Self::Text(_) => formatter.write_str("Text(***)"),
        }
    }
}

impl From<bool> for SettingValue {
    fn from(is_on: bool) -> Self {
        Self::Toggle(is_on)
    }
}

impl From<String> for SettingValue {
    fn from(text: String) -> Self {
        Self::Text(Zeroizing::new(text))
    }
}

impl From<&str> for SettingValue {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl Settings {
    pub(super) fn get(&self, key: &str) -> Option<&SettingValue> {
        self.0.get(key)
    }

    /// An empty text clears the setting, so the plugin finds nothing under its name.
    pub(super) fn set(&mut self, manifest: &Manifest, key: &str, value: SettingValue) -> Result<(), SettingError> {
        let setting = find_setting(manifest, key).ok_or_else(|| SettingError::Unknown(key.to_owned()))?;

        let value = if setting.kind == SettingKind::Url { value.trimmed() } else { value };

        if holds_text(&setting.kind) && value.as_text() == Some("") {
            self.0.remove(key);

            return Ok(());
        }

        check(setting, &value)?;
        self.0.insert(key.to_owned(), value);

        Ok(())
    }

    /// `None` clears the setting. The value has to come from settings that were checked against the same manifest.
    pub(super) fn replace(&mut self, key: &str, value: Option<SettingValue>) {
        match value {
            Some(value) => self.0.insert(key.to_owned(), value),
            None => self.0.remove(key),
        };
    }

    /// The values that still fit after the manifest `old` gave way to `new`.
    pub(super) fn carried_over(&self, old: &Manifest, new: &Manifest) -> Self {
        let values = new.settings.iter().filter_map(|setting| {
            let value = self.get(&setting.key)?;
            let is_kept = can_change_into(find_setting(old, &setting.key)?, setting) && check(setting, value).is_ok();

            is_kept.then(|| (setting.key.clone(), value.clone()))
        });

        Self(values.collect())
    }

    /// `hosts` are the sites the user agreed to.
    pub(super) fn configuration(
        &self,
        manifest: &Manifest,
        hosts: &[HostPattern],
        language: Language,
    ) -> Configuration {
        let addresses = self.texts_of(manifest, &SettingKind::Url);
        let own_servers = addresses.filter_map(|text| Access::server_of(&address(text)?)).collect();
        let secrets = self.texts_of(manifest, &SettingKind::Secret).map(|text| text.to_owned().into()).collect();

        Configuration { access: Access { hosts: hosts.to_vec(), own_servers }, secrets, json: self.to_json(language) }
    }

    /// What `Runner::configure` takes.
    pub(super) fn to_json(&self, language: Language) -> Zeroizing<String> {
        let told = Told { language: language.code(), settings: self };

        // Not through `serde_json::Value`, which would leave copies of the secrets in memory.
        #[expect(clippy::expect_used, reason = "a `Result` here would make every caller handle what cannot happen")]
        serde_json::to_string(&told).expect("texts and booleans under text keys always make valid JSON").into()
    }

    fn texts_of(&self, manifest: &Manifest, kind: &SettingKind) -> impl Iterator<Item = &str> {
        let settings = manifest.settings.iter().filter(move |setting| setting.kind == *kind);

        settings.filter_map(|setting| self.get(&setting.key)?.as_text())
    }
}

fn find_setting<'manifest>(manifest: &'manifest Manifest, key: &str) -> Option<&'manifest Setting> {
    manifest.settings.iter().find(|setting| setting.key == key)
}

/// Whether a value given to `old` can go on as the value of `new` without the user.
fn can_change_into(old: &Setting, new: &Setting) -> bool {
    let was_secret = old.kind == SettingKind::Secret;
    let was_address = old.kind == SettingKind::Url;

    match new.kind {
        SettingKind::Secret => true,
        // The plugin reaches the address even on the local network, so the user has to have typed it in as one. The
        // options of a select, for example, are written by the author.
        SettingKind::Url => was_address,
        // The rest is not hidden on the screen.
        SettingKind::Text | SettingKind::Toggle | SettingKind::Select(_) | SettingKind::Action => !was_secret,
    }
}

fn holds_text(kind: &SettingKind) -> bool {
    match kind {
        SettingKind::Text | SettingKind::Secret | SettingKind::Url | SettingKind::Select(_) => true,
        SettingKind::Toggle | SettingKind::Action => false,
    }
}

fn address(text: &str) -> Option<Url> {
    Url::parse(text).ok().filter(|url| matches!(url.scheme(), "http" | "https"))
}

fn check(setting: &Setting, value: &SettingValue) -> Result<(), SettingError> {
    let refused = |reason: fn(String) -> SettingError| Err(reason(setting.key.clone()));

    if setting.kind == SettingKind::Action {
        return refused(SettingError::Button);
    }

    let is_right_type = match value {
        SettingValue::Text(_) => holds_text(&setting.kind),
        SettingValue::Toggle(_) => setting.kind == SettingKind::Toggle,
    };

    if !is_right_type {
        return refused(SettingError::WrongType);
    }

    let Some(text) = value.as_text() else { return Ok(()) };

    match &setting.kind {
        SettingKind::Url if address(text).is_none() => refused(SettingError::NotAnAddress),
        SettingKind::Select(options) if !options.iter().any(|option| option.id == text) => {
            refused(SettingError::NotAnOption)
        }
        SettingKind::Text
        | SettingKind::Secret
        | SettingKind::Url
        | SettingKind::Toggle
        | SettingKind::Select(_)
        | SettingKind::Action => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::manifest::PluginId;

    fn manifest(settings: &serde_json::Value) -> Manifest {
        let manifest = json!({
            "id": PluginId::parse("a.a").unwrap(), "name": "A", "version": "1.0.0", "hosts": [], "settings": settings,
            "sections": [], "sources": [], "search": [],
        });

        serde_json::from_value(manifest).unwrap()
    }

    fn all_kinds() -> Manifest {
        let options = json!([{ "id": "hd", "title": "HD" }, { "id": "sd", "title": "SD" }]);

        manifest(&json!([
            { "key": "name", "title": "Name", "kind": "text" },
            { "key": "token", "title": "Token", "kind": "secret" },
            { "key": "server", "title": "Server", "kind": "url" },
            { "key": "adult", "title": "Adult", "kind": "toggle" },
            { "key": "quality", "title": "Quality", "kind": { "select": options } },
            { "key": "login", "title": "Log in", "kind": "action" },
        ]))
    }

    fn filled(values: &[(&str, SettingValue)]) -> Settings {
        let mut settings = Settings::default();

        for (key, value) in values {
            settings.set(&all_kinds(), key, value.clone()).unwrap();
        }

        settings
    }

    #[test]
    fn every_kind_takes_only_its_own_values() {
        let refusal = |key: &str, value: SettingValue| Settings::default().set(&all_kinds(), key, value).unwrap_err();

        filled(&[("name", "a".into()), ("token", "b".into()), ("adult", true.into()), ("quality", "sd".into())]);

        assert_eq!(refusal("nothing", "a".into()), SettingError::Unknown("nothing".to_owned()));
        assert_eq!(refusal("login", true.into()), SettingError::Button("login".to_owned()));
        assert_eq!(refusal("adult", "yes".into()), SettingError::WrongType("adult".to_owned()));
        assert_eq!(refusal("token", true.into()), SettingError::WrongType("token".to_owned()));
        assert_eq!(refusal("quality", "4k".into()), SettingError::NotAnOption("quality".to_owned()));

        for text in ["nas", "nas:8096", "ftp://nas", "https://"] {
            assert_eq!(refusal("server", text.into()), SettingError::NotAnAddress("server".to_owned()), "{text}");
        }
    }

    #[test]
    fn an_empty_text_clears_the_setting() {
        let mut settings = filled(&[("server", "http://nas/".into()), ("name", "a".into())]);

        settings.set(&all_kinds(), "server", " ".into()).unwrap();
        settings.set(&all_kinds(), "name", "".into()).unwrap();

        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn the_plugin_gets_its_values_and_the_way_to_its_server() {
        let settings = filled(&[
            ("server", " http://192.168.1.5:8096/tv ".into()),
            ("token", "hunter2".into()),
            ("adult", false.into()),
        ]);

        let Configuration { access, secrets, json } = settings.configuration(&all_kinds(), &[], Language::Russian);
        let told: serde_json::Value = serde_json::from_str(&json).unwrap();
        let secrets: Vec<&str> = secrets.iter().map(|secret| secret.as_str()).collect();
        let expected = json!({ "server": "http://192.168.1.5:8096/tv", "token": "hunter2", "adult": false });

        assert_eq!(access.own_servers, [("192.168.1.5".to_owned(), 8096)]);
        assert_eq!(secrets, ["hunter2"]);
        assert_eq!(told, json!({ "language": "ru", "settings": expected }));
    }

    #[test]
    fn values_survive_an_update_while_they_fit() {
        let values = [("name", "a".into()), ("token", "b".into()), ("adult", true.into()), ("quality", "sd".into())];
        let old = filled(&values);
        let new = manifest(&json!([
            { "key": "name", "title": "Name", "kind": "secret" },
            { "key": "adult", "title": "Adult", "kind": "text" },
            { "key": "quality", "title": "Quality", "kind": { "select": [{ "id": "hd", "title": "HD" }] } },
            { "key": "token", "title": "Token", "kind": "text" },
        ]));

        let kept = old.carried_over(&all_kinds(), &new);

        assert_eq!(kept, filled(&[("name", "a".into())]));
        assert_eq!(old.carried_over(&all_kinds(), &all_kinds()), old);
    }

    #[test]
    fn only_an_address_becomes_an_address() {
        let setting = |kind: &serde_json::Value| manifest(&json!([{ "key": "a", "title": "A", "kind": kind }]));
        let address = "http://192.168.1.1/";
        let new = setting(&json!("url"));

        for kind in [json!({ "select": [{ "id": address, "title": "HD" }] }), json!("text"), json!("secret")] {
            let old = setting(&kind);
            let mut settings = Settings::default();
            settings.set(&old, "a", address.into()).unwrap();

            assert_eq!(settings.carried_over(&old, &new), Settings::default(), "{kind}");
        }

        let mut settings = Settings::default();
        settings.set(&new, "a", address.into()).unwrap();

        assert_eq!(settings.carried_over(&new, &new), settings);
    }

    #[test]
    fn logs_show_no_text() {
        let settings = filled(&[("token", "hunter2".into()), ("adult", true.into())]);

        assert_eq!(format!("{settings:?}"), r#"Settings({"adult": Toggle(true), "token": Text(***)})"#);
    }
}
