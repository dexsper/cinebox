//! Settings, TMDB: where the catalog comes from, and a check of the key or the proxy.

use cinebox_core::{PosterSize, Settings};
use cinebox_tmdb::ProxyInfo;
use egui::Ui;
use egui_async::Bind;
use egui_material_icons::icons::{ICON_KEY, ICON_MOVIE};
use rust_i18n::t;

use super::catalog::CategoryId;
use super::category::{Entry, OnePage};
use super::controls::{Action, Labeled, clear_cache_row, probe_row, probe_spinner, select_row};
use super::fields::{self, Field};
use crate::services::Services;
use crate::services::jobs::{self, JobError};
use crate::services::settings_input::{InputKind, KeyHint, tmdb_key_hint, tmdb_url_ok};
use crate::theme::Theme;

const FIELDS: &[Field] = &[
    Field::Text {
        label: "settings.tmdb_proxy_url",
        hint: Some("settings.tmdb_proxy_url_hint"),
        placeholder: "https://tmdb.example.com",
        kind: InputKind::TmdbUrl,
        check: Some(check_tmdb_url),
        get: |settings| settings.tmdb.proxy_url.clone(),
        set: |settings, value| settings.tmdb.proxy_url = value,
    },
    Field::When {
        // A proxy that sends its own key has no use for the viewer's.
        visible: |svc| !svc.settings.tmdb.keyless,
        field: &Field::Secret {
            label: "settings.api_key",
            hint: Some("settings.tmdb_api_key_hint"),
            kind: InputKind::Key,
            check: Some(check_tmdb_key),
            get: |settings| settings.tmdb.api_key.clone(),
            set: |settings, value| settings.tmdb.api_key = value,
        },
    },
    Field::Choice { id: "poster-size", label: "settings.poster_size", hint: None, choose: choose_poster_size },
];

pub(super) struct Tmdb {
    /// How the last check went: of the key, or of the server at a new address.
    check: Bind<String, JobError>,
}

impl Default for Tmdb {
    fn default() -> Self {
        Self { check: Bind::new(true) }
    }
}

impl OnePage for Tmdb {
    const ENTRY: Entry = Entry {
        id: CategoryId::Tmdb,
        key: "tmdb",
        title: "settings.tmdb",
        subtitle: "settings.tmdb_hint",
        icon: ICON_MOVIE,
    };

    fn body(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) {
        if let Some(proxy) = svc.take_found_proxy() {
            self.check.fill(Ok(proxy_note(&proxy)));
        }

        let proxy_url = svc.settings.tmdb.proxy_url.clone();
        fields::show(ui, svc, theme, FIELDS);
        self.check_row(ui, svc, theme);

        if clear_cache_row(ui, theme) {
            svc.clear_tmdb_cache();
        }

        // Last, because the click that takes the focus from the address may also start a check of the key.
        if proxy_url != svc.settings.tmdb.proxy_url {
            self.check.clear();
            svc.ask_tmdb_proxy();
        }
    }
}

impl Tmdb {
    fn check_row(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) {
        let tmdb = svc.tmdb_ctx();
        let db = svc.db.clone();
        let action = Action { icon: ICON_KEY, label: &t!("settings.check_api_key") };
        probe_row(ui, theme, action, &mut self.check, || jobs::ping_tmdb(tmdb, db));

        if svc.is_asking_tmdb_proxy() {
            probe_spinner(ui, theme);
        }
    }
}

fn choose_poster_size(ui: &mut Ui, theme: &Theme, field: Labeled<'_>, settings: &mut Settings) -> bool {
    select_row(ui, theme, field, &mut settings.tmdb.poster_size, PosterSize::ALL)
}

fn check_tmdb_key(key: &str) -> Option<&'static str> {
    tmdb_key_hint(key).map(|hint| match hint {
        KeyHint::AccessToken => "settings.tmdb_key_token",
        KeyHint::BadFormat => "settings.tmdb_key_format",
    })
}

fn check_tmdb_url(url: &str) -> Option<&'static str> {
    (!tmdb_url_ok(url)).then_some("settings.tmdb_url_needs_https")
}

fn proxy_note(info: &ProxyInfo) -> String {
    let version = info.version.as_str();

    if info.key_required {
        return t!("settings.tmdb_proxy_with_key", version = version).into_owned();
    }

    t!("settings.tmdb_proxy_keyless", version = version).into_owned()
}
