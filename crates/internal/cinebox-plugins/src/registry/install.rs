//! Installing what the user agreed to, and removing it.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::look::{Candidate, Code, Relation};
use super::origin::Origin;
use super::records::{Record, Release};
use super::settings::Settings;
use super::{Inner, Registry, RegistryError};
use crate::manifest::PluginId;

/// What becomes of the storage, the settings and the secrets of the plugin that is replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldData {
    /// The new code goes on with them, unless it comes from another place: see [`Relation::OtherSource`].
    Keep,

    Erase,
}

impl Inner {
    /// Stop `plugin` for good and erase what it stored. A plugin that is not installed may have left something too.
    async fn erase(&self, plugin: &PluginId) -> Result<(), RegistryError> {
        // Off first, so nobody starts the plugin again while its data goes away.
        match self.turn_off(plugin).await {
            // What the app still has of the plugin belongs to no installation from now on.
            Ok(()) => {
                self.ended_installations.fetch_add(1, Ordering::SeqCst);
            }
            Err(RegistryError::NotInstalled(_)) => {}
            Err(error) => return Err(error),
        }

        Ok(self.store.forget(plugin).await?)
    }

    async fn install(self: Arc<Self>, candidate: Candidate, old_data: OldData) -> Result<(), RegistryError> {
        let Candidate { source, manifest, relation, code: Code { plugin, hash, bundle }, .. } = candidate;
        let folder = self.code.write().await;

        if Relation::between(&self.ledger.snapshot(), &source, &manifest) != relation {
            return Err(RegistryError::Outdated(plugin));
        }

        // The code comes first: an interrupted installation leaves code without a record, never the other way round.
        folder.write(&plugin, &hash, bundle).await.map_err(RegistryError::Code)?;

        let is_data_kept = relation.can_keep_data() && old_data == OldData::Keep;
        let is_same_code = self.ledger.get(&plugin).is_some_and(|before| before.current.hash == hash);
        let is_only_restarted = is_data_kept && is_same_code;

        if !is_data_kept {
            self.erase(&plugin).await?;
        }

        let origin = Origin(self.ended_installations.load(Ordering::SeqCst));

        let installed = self.ledger.change(|records| {
            if let Some(record) = records.get_mut(&plugin).filter(|_| is_data_kept) {
                Arc::make_mut(record).reinstall(source, hash, manifest);

                return Ok(());
            }

            let current = Release::new(hash, manifest, Settings::default());
            let record = Record { origin, ..Record::new(source, current) };
            records.insert(plugin.clone(), Arc::new(record));

            Ok(())
        });

        installed.await?;
        self.living.close(&plugin).await;
        self.forget_error(&plugin);

        // The record says the same as before, and nobody would see in it that the plugin starts anew.
        if is_only_restarted {
            self.actions.note(&plugin);
        }

        self.clean(&folder).await;

        Ok(())
    }

    async fn remove(self: Arc<Self>, plugin: PluginId) -> Result<(), RegistryError> {
        let folder = self.code.write().await;
        self.record(&plugin)?;
        self.erase(&plugin).await?;

        let removed = self.ledger.change(|records| {
            records.remove(&plugin);

            Ok(())
        });

        removed.await?;
        self.forget_error(&plugin);
        self.clean(&folder).await;

        Ok(())
    }
}

impl Registry {
    /// Install the code the user has seen and agreed to, with all its hosts, and turn it on.
    ///
    /// A plugin with the same id from another source is erased first, with everything it stored. For the rest
    /// `old_data` decides. The user has to answer that when [`Candidate::has_unknown_author`]: whoever wrote the new
    /// file gets the passwords the user gave to the old one.
    ///
    /// # Errors
    ///
    /// [`RegistryError::Outdated`] when the plugin with this id changed after the look, so the user was told
    /// something else than what would happen now.
    pub async fn install(&self, candidate: Candidate, old_data: OldData) -> Result<(), RegistryError> {
        self.finish(|inner| inner.install(candidate, old_data)).await
    }

    /// Stop `plugin` and erase its code, storage, settings and secrets. What the user keeps stays: its cards in the lists
    /// and in the history, without their `play` and the addresses of their posters, the posters themselves, and where
    /// each file was left.
    ///
    /// After an error the plugin may be turned off already. Removing it once more goes on from there.
    pub async fn remove(&self, plugin: &PluginId) -> Result<(), RegistryError> {
        let plugin = plugin.clone();

        self.finish(|inner| inner.remove(plugin)).await
    }
}
