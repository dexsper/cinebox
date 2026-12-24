//! What the log hears of pictures of plugins that failed.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cinebox_plugins::PluginId;
use tracing::warn;

use super::PictureError;
use crate::i18n::errors::error_chain;

/// Enough to see what is wrong. An error may name the host, and a site may give every picture a host of its own.
const MAX_TOLD_CAUSES: usize = 3;

/// The causes that the log knows for each plugin. A site that is down fails a whole page of pictures, and one line says
/// it for all of them.
#[derive(Debug, Default)]
pub(super) struct Failures {
    // Causes are only put in and taken out whole, so a poisoned lock still holds a valid map.
    told: Mutex<HashMap<PluginId, Vec<String>>>,
}

impl Failures {
    fn told(&self) -> MutexGuard<'_, HashMap<PluginId, Vec<String>>> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn log(&self, plugin: &PluginId, error: &PictureError) {
        let cause = error_chain(error);

        if self.is_news(plugin, &cause) {
            warn!(%plugin, cause, "a picture of a plugin failed to load, others with this cause are not logged");
        }
    }

    /// `true` once for each cause.
    fn is_news(&self, plugin: &PluginId, cause: &str) -> bool {
        let mut told = self.told();
        let causes = told.entry(plugin.clone()).or_default();

        if causes.len() >= MAX_TOLD_CAUSES || causes.iter().any(|known| known == cause) {
            return false;
        }

        causes.push(cause.to_owned());

        true
    }

    /// For a plugin whose pictures are asked for again, so that what fails then is told again.
    pub(super) fn forget(&self, plugin: &PluginId) {
        self.told().remove(plugin);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: &str = "the server is too slow";

    fn plugin(id: &str) -> PluginId {
        PluginId::parse(id).unwrap()
    }

    #[test]
    fn a_cause_is_told_once_for_each_plugin() {
        let failures = Failures::default();
        let (films, music) = (plugin("test.films"), plugin("test.music"));

        let told = [&films, &films, &music].map(|plugin| failures.is_news(plugin, DOWN));

        assert_eq!(told, [true, false, true]);
    }

    #[test]
    fn a_site_with_a_cause_for_each_picture_does_not_fill_the_log() {
        let failures = Failures::default();
        let films = plugin("test.films");

        let causes = (0..100).map(|host| format!("cannot reach {host}.example.com"));
        let told_count = causes.filter(|cause| failures.is_news(&films, cause)).count();

        assert_eq!(told_count, MAX_TOLD_CAUSES);
    }

    #[test]
    fn a_cause_is_told_again_after_the_plugin_has_changed() {
        let failures = Failures::default();
        let films = plugin("test.films");
        let _is_news = failures.is_news(&films, DOWN);

        failures.forget(&films);

        assert!(failures.is_news(&films, DOWN));
    }
}
