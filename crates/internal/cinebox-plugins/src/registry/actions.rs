//! How often the actions among the settings of plugins came to a good end, or the user installed the same code again.
//!
//! Such an action may log the user in and keep the token in the storage of its plugin, and code installed again starts
//! anew. Afterwards the plugin may answer as if a setting had changed, though none has.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::manifest::PluginId;

#[derive(Debug, Default)]
pub(super) struct Actions {
    // Entries are only put in and replaced whole, so a poisoned lock still holds a valid map.
    by_plugin: Mutex<HashMap<PluginId, u64>>,

    /// Of all plugins.
    total: AtomicU64,
}

impl Actions {
    /// Takes no lock.
    pub(super) fn total(&self) -> u64 {
        self.total.load(Ordering::SeqCst)
    }

    pub(super) fn of(&self, plugin: &PluginId) -> u64 {
        self.by_plugin().get(plugin).copied().unwrap_or_default()
    }

    pub(super) fn note(&self, plugin: &PluginId) {
        *self.by_plugin().entry(plugin.clone()).or_default() += 1;

        // Last: whoever sees the new total sees the new count of the plugin too.
        self.total.fetch_add(1, Ordering::SeqCst);
    }

    fn by_plugin(&self) -> MutexGuard<'_, HashMap<PluginId, u64>> {
        self.by_plugin.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
