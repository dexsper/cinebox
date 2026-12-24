//! Which pictures of plugins that failed may load after all.

use std::collections::HashSet;

use cinebox_plugins::{Installed, PluginId};

use crate::services::plugins::{Plugins, Watch};

#[derive(Default)]
pub(super) struct Retry {
    watch: Watch,

    /// The plugins at the last look.
    known: Vec<Installed>,

    /// The keys of pictures that began to load before their plugin changed. If one fails, that says nothing.
    outdated: HashSet<String>,
}

impl Retry {
    /// The plugins that may load more now than at the last look. The registry gives no new pictures of one that is
    /// turned off.
    #[must_use]
    pub(super) fn changed(&mut self, plugins: &Plugins) -> Vec<PluginId> {
        if !self.watch.has_news(plugins) {
            return Vec::new();
        }

        let Some(registry) = plugins.registry() else { return Vec::new() };

        let known = std::mem::replace(&mut self.known, registry.installed());
        let turned_on = self.known.iter().filter(|plugin| plugin.is_on());
        let changed = turned_on.filter(|plugin| {
            let mut before = known.iter().filter(|before| before.is_on());

            !before.any(|before| before.manifest().id == plugin.manifest().id && plugin.answers_as(before))
        });

        changed.map(|plugin| plugin.manifest().id.clone()).collect()
    }

    pub(super) fn outdate<'key>(&mut self, keys: impl Iterator<Item = &'key String>) {
        self.outdated.extend(keys.cloned());
    }

    /// Whether the picture that has just come began to load before its plugin changed.
    pub(super) fn forget(&mut self, key: &str) -> bool {
        self.outdated.remove(key)
    }
}
