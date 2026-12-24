//! What is known about each installed plugin, and what an update or a failed start does to it.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::sync::Arc;
use std::time::SystemTime;

use semver::Version;
use serde::{Deserialize, Serialize};

use super::code::CodeHash;
use super::origin::{Edition, Origin};
use super::settings::{Configuration, SettingError, SettingValue, Settings};
use super::source::InstallSource;
use crate::manifest::{HostPattern, Language, Manifest, PluginId};
use crate::runtime::StopReason;

pub(super) type Records = BTreeMap<PluginId, Arc<Record>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub(super) source: InstallSource,

    pub(super) is_on: bool,

    /// Why the plugin was turned off without the user.
    pub(super) off_reason: Option<StopReason>,

    pub(super) current: Release,

    /// The version before `current`, until `current` has started once.
    pub(super) previous: Option<Release>,

    pub(super) update: Option<Update>,

    /// The last version that could not start. The same code is not tried again by itself.
    pub(super) refused: Option<RefusedUpdate>,

    /// The code that is being started right now. What is left here when the app opens took the whole app down.
    pub(super) starting: BTreeSet<CodeHash>,

    /// When the link was last asked for a new version.
    pub(super) checked_at: Option<SystemTime>,

    /// Another one once the data of the plugin was erased. Not stored: the default is right after a restart.
    #[serde(skip)]
    pub(super) origin: Origin,
}

/// A version the user agreed to, with everything that comes back when the next one does not start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Release {
    pub(super) hash: CodeHash,

    pub(super) manifest: Manifest,

    /// The sites the user agreed to. The plugin reaches no others, whatever its code says.
    pub(super) hosts: Vec<HostPattern>,

    pub(super) settings: Settings,
}

/// A version that is downloaded and checked, but does not run yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub(super) hash: CodeHash,

    pub(super) manifest: Manifest,

    pub(super) is_ready: bool,
}

/// A new version that could not start, so the plugin went on with the one before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefusedUpdate {
    pub(super) hash: CodeHash,

    pub(super) version: Option<Version>,

    pub(super) reason: StopReason,
}

/// Which version is the current one once a start has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AfterStart {
    /// The one from before the start.
    Stays,

    /// The one before that, because the start failed.
    WentBack,
}

impl Record {
    pub(super) fn new(source: InstallSource, current: Release) -> Self {
        Self {
            source,
            is_on: true,
            off_reason: None,
            current,
            previous: None,
            update: None,
            refused: None,
            starting: BTreeSet::new(),
            checked_at: None,
            origin: Origin::default(),
        }
    }

    /// Of what the current version answers.
    pub(super) fn edition(&self) -> Edition {
        Edition { code: self.current.hash.clone(), origin: self.origin }
    }

    /// Every version whose code has to stay on disk.
    pub(super) fn hashes(&self) -> impl Iterator<Item = &CodeHash> {
        let releases = [Some(&self.current), self.previous.as_ref()].into_iter().flatten();
        let update = self.update.as_ref().map(|update| &update.hash);

        releases.map(|release| &release.hash).chain(update)
    }

    /// Goes on to another version of the plugin. The user's settings go along as far as they fit.
    pub(super) fn replace(&mut self, hash: CodeHash, manifest: Manifest) {
        let settings = self.current.settings.carried_over(&self.current.manifest, &manifest);
        let replaced = mem::replace(&mut self.current, Release::new(hash, manifest, settings));

        // A version that has not started yet is no way back, so the one before it stays.
        let way_back = self.previous.take().unwrap_or(replaced);

        self.previous = Some(way_back).filter(|release| release.hash != self.current.hash);
        self.update = None;
    }

    /// Goes on to a version the user picked by hand, which also gives code that was refused another chance.
    pub(super) fn reinstall(&mut self, source: InstallSource, hash: CodeHash, manifest: Manifest) {
        self.replace(hash, manifest);
        self.source = source;
        self.is_on = true;
        self.off_reason = None;
        self.refused = None;
    }

    /// The version before keeps up with the user: what is changed now stays changed when that version comes back.
    pub(super) fn set_setting(&mut self, key: &str, value: SettingValue) -> Result<(), SettingError> {
        self.current.settings.set(&self.current.manifest, key, value)?;

        if let Some(previous) = &mut self.previous {
            previous.follow(&self.current, key);
        }

        Ok(())
    }

    /// Takes the mark of a start away. After a failure returns to the version before, if there is one.
    pub(super) fn end_start(&mut self, hash: &CodeHash, failure: Option<&StopReason>) -> AfterStart {
        self.starting.remove(hash);

        // The user may have installed another version in the meantime.
        if self.current.hash != *hash {
            return AfterStart::Stays;
        }

        match failure {
            None => {
                self.forget_previous();

                AfterStart::Stays
            }
            // The code never got its turn, so nothing is known about it, and another version would not do better.
            Some(StopReason::Closed | StopReason::NoRoom) => AfterStart::Stays,
            Some(reason) => self.go_back(reason),
        }
    }

    /// Turns the marks of a run that never ended into what they mean.
    pub(super) fn settle(&mut self) {
        let mut starting = mem::take(&mut self.starting);
        let was_current_starting = starting.remove(&self.current.hash);

        // Only the current version runs. Other code is started to look at an update, and can be refused without harm.
        if let Some(hash) = starting.pop_last() {
            self.refused = Some(RefusedUpdate { hash, version: None, reason: StopReason::AppCrashed });
        }

        if was_current_starting {
            self.is_on = false;
            self.off_reason = Some(StopReason::AppCrashed);
            self.go_back(&StopReason::AppCrashed);
        }
    }

    fn go_back(&mut self, reason: &StopReason) -> AfterStart {
        let Some(previous) = self.previous.take() else { return AfterStart::Stays };

        let failed = mem::replace(&mut self.current, previous);

        // Code that only could not be read is downloaded again with the next check, which mends it.
        if reason.is_fault_of_code() {
            let version = Some(failed.manifest.version);
            self.refused = Some(RefusedUpdate { hash: failed.hash, version, reason: reason.clone() });
        }

        AfterStart::WentBack
    }

    fn forget_previous(&mut self) {
        // Only the first start after an update tells that the plugin has got over the version that was refused.
        if self.previous.take().is_some() {
            self.refused = None;
        }
    }
}

impl Release {
    /// A version whose hosts the user has just agreed to, or had agreed to before.
    pub(super) fn new(hash: CodeHash, manifest: Manifest, settings: Settings) -> Self {
        Self { hash, hosts: manifest.hosts.clone(), manifest, settings }
    }

    /// Those of `hosts` that the user has not agreed to.
    pub(super) fn new_hosts(&self, hosts: &[HostPattern]) -> Vec<HostPattern> {
        let is_agreed = |host: &HostPattern| self.hosts.iter().any(|agreed| agreed.covers(host));

        hosts.iter().filter(|host| !is_agreed(host)).cloned().collect()
    }

    /// Repeats a change of the setting `key` that was made in `newer`. A value that does not fit here changes nothing.
    fn follow(&mut self, newer: &Self, key: &str) {
        let is_cleared = newer.settings.get(key).is_none();
        let fitting = newer.settings.carried_over(&newer.manifest, &self.manifest).get(key).cloned();

        if is_cleared || fitting.is_some() {
            self.settings.replace(key, fitting);
        }
    }

    pub(super) fn configuration(&self, language: Language) -> Configuration {
        self.settings.configuration(&self.manifest, &self.hosts, language)
    }

    /// The order of the versions; what is written after `+` does not count.
    pub(super) fn compare(&self, manifest: &Manifest) -> Ordering {
        self.manifest.version.cmp_precedence(&manifest.version)
    }
}

impl Update {
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Whether it can be applied. Otherwise the user has to agree to it first.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.is_ready
    }
}

impl RefusedUpdate {
    /// `None` when the code failed before it could tell its version.
    #[must_use]
    pub fn version(&self) -> Option<&Version> {
        self.version.as_ref()
    }

    #[must_use]
    pub fn reason(&self) -> &StopReason {
        &self.reason
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn hash(digit: &str) -> CodeHash {
        serde_json::from_value(json!(digit.repeat(64))).unwrap()
    }

    fn manifest(version: &str, setting: &str) -> Manifest {
        let manifest = json!({
            "id": "a.a", "name": "A", "version": version, "hosts": [], "sections": [], "sources": [], "search": [],
            "settings": [{ "key": setting, "title": "Setting", "kind": "text" }],
        });

        serde_json::from_value(manifest).unwrap()
    }

    /// Version 1.0.0 with the hash `a` and a value for its setting `old`.
    fn record() -> Record {
        let settings = serde_json::from_value(json!({ "old": "value" })).unwrap();

        Record::new(
            InstallSource::File("a.zip".to_owned()),
            Release::new(hash("a"), manifest("1.0.0", "old"), settings),
        )
    }

    /// The same after an update to version 2.0.0 with the hash `b`, which has not started yet.
    fn updated_record(setting: &str) -> Record {
        let mut record = record();
        record.replace(hash("b"), manifest("2.0.0", setting));

        record
    }

    #[test]
    fn a_version_that_does_not_start_gives_way_to_the_one_before() {
        let first = record();
        let mut updated = record();
        updated.replace(hash("b"), manifest("2.0.0", "new"));
        updated.replace(hash("c"), manifest("3.0.0", "new"));

        assert_eq!(updated.current.settings, Settings::default());
        assert_eq!(updated.end_start(&hash("c"), Some(&StopReason::TooSlow)), AfterStart::WentBack);
        assert_eq!(updated.current, first.current);

        let refused = updated.refused.as_ref().unwrap();

        assert_eq!((refused.version(), refused.reason()), (Some(&Version::new(3, 0, 0)), &StopReason::TooSlow));
    }

    #[test]
    fn a_failure_without_a_version_before_changes_nothing() {
        let mut record = record();
        let before = record.clone();

        assert_eq!(record.end_start(&hash("a"), Some(&StopReason::TooSlow)), AfterStart::Stays);
        assert_eq!(record, before);
    }

    #[test]
    fn the_first_good_start_forgets_the_version_before() {
        let mut updated = updated_record("new");

        assert_eq!(updated.end_start(&hash("b"), None), AfterStart::Stays);
        assert_eq!(updated.previous, None);
    }

    #[test]
    fn a_start_in_which_the_code_never_ran_keeps_the_way_back() {
        for reason in [StopReason::Closed, StopReason::NoRoom] {
            let mut updated = updated_record("new");
            let before = updated.clone();

            assert_eq!(updated.end_start(&hash("b"), Some(&reason)), AfterStart::Stays, "{reason}");
            assert_eq!(updated, before, "{reason}");
        }
    }

    #[test]
    fn the_end_of_a_start_of_older_code_changes_nothing() {
        let mut updated = updated_record("new");
        let before = updated.clone();

        assert_eq!(updated.end_start(&hash("a"), None), AfterStart::Stays);
        assert_eq!(updated.end_start(&hash("a"), Some(&StopReason::Hung)), AfterStart::Stays);
        assert_eq!(updated, before);
    }

    #[test]
    fn code_that_cannot_be_read_gives_way_but_is_not_refused() {
        let mut updated = updated_record("new");

        assert_eq!(updated.end_start(&hash("b"), Some(&StopReason::Damaged)), AfterStart::WentBack);
        assert_eq!((updated.current.hash, updated.refused), (hash("a"), None));
    }

    #[test]
    fn the_version_before_follows_the_changes_of_the_user() {
        let mut updated = updated_record("old");
        let settings_before = |record: &Record| record.previous.as_ref().unwrap().settings.clone();

        updated.set_setting("old", "changed".into()).unwrap();

        assert_eq!(settings_before(&updated).get("old"), Some(&"changed".into()));

        updated.set_setting("old", "".into()).unwrap();

        assert_eq!(settings_before(&updated), Settings::default());
    }

    #[test]
    fn the_version_before_keeps_what_a_change_does_not_fit() {
        let mut updated = updated_record("new");

        updated.set_setting("new", "changed".into()).unwrap();

        assert_eq!(updated.previous.unwrap(), record().current);
    }

    #[test]
    fn a_mark_left_on_the_current_version_turns_the_plugin_off() {
        let mut updated = updated_record("new");
        updated.starting = BTreeSet::from([hash("b")]);

        updated.settle();

        assert_eq!((updated.is_on, updated.off_reason), (false, Some(StopReason::AppCrashed)));
        assert_eq!(updated.current.hash, hash("a"));
        assert_eq!(updated.refused.unwrap().hash, hash("b"));
        assert_eq!(updated.starting, BTreeSet::new());
    }

    #[test]
    fn a_mark_left_on_an_update_only_refuses_the_update() {
        let mut record = record();
        record.starting = BTreeSet::from([hash("b")]);

        record.settle();

        assert_eq!((record.is_on, record.off_reason), (true, None));
        assert_eq!(record.current.hash, hash("a"));
        assert_eq!(record.refused.unwrap().hash, hash("b"));
    }
}
