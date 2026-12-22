//! New versions of plugins from a link: when to look for them, which ones install themselves, and which ones wait.

use std::cmp::Ordering;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use semver::Version;

use super::look::{Code, LookError};
use super::records::{Record, RefusedUpdate, Update};
use super::source::InstallSource;
use super::{Inner, Registry, RegistryError};
use crate::manifest::{Manifest, PluginId};

const UPDATE_INTERVAL: Duration = Duration::from_hours(24);

/// What the link of a plugin leads to now.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum UpdateCheck {
    UpToDate,

    /// [`Registry::apply_update`] installs it. The user has agreed to all its hosts before.
    Ready,

    /// It asks for new hosts, or is the installed version with other code. The old code goes on until the user agrees.
    NeedsConsent,

    /// Never installed by itself. The user may still take it, starting with [`Registry::look_at_link`].
    Older(Version),

    /// This very code has failed to start before, and is not tried again.
    Refused,
}

impl From<&Update> for UpdateCheck {
    fn from(update: &Update) -> Self {
        if update.is_ready { Self::Ready } else { Self::NeedsConsent }
    }
}

impl Record {
    fn is_update_due(&self, now: SystemTime) -> bool {
        let is_from_link = matches!(self.source, InstallSource::Link(_));

        // A last check in the future means that the clock was wrong then or is wrong now.
        let age = self.checked_at.and_then(|checked_at| now.duration_since(checked_at).ok());

        self.is_on && is_from_link && age.is_none_or(|age| age >= UPDATE_INTERVAL)
    }

    /// `None` for code that was not seen before.
    fn known_code(&self, code: &Code) -> Option<UpdateCheck> {
        if self.current.hash == code.hash {
            return Some(UpdateCheck::UpToDate);
        }

        if self.refused.as_ref().is_some_and(|refused| refused.hash == code.hash) {
            return Some(UpdateCheck::Refused);
        }

        self.update.as_ref().filter(|update| update.hash == code.hash).map(UpdateCheck::from)
    }

    /// `None` when `manifest` is older than the installed version.
    fn update_to(&self, code: &Code, manifest: Manifest) -> Option<Update> {
        let is_ready = match self.current.compare(&manifest) {
            Ordering::Less => self.current.new_hosts(&manifest.hosts).is_empty(),
            // One version stands for one code. When the code changes under it, somebody may have tampered with it.
            Ordering::Equal => false,
            Ordering::Greater => return None,
        };

        Some(Update { hash: code.hash.clone(), manifest, is_ready })
    }
}

impl Inner {
    async fn note_check(&self, plugin: &PluginId, now: SystemTime) -> Result<(), RegistryError> {
        let change = self.ledger.change_record(plugin, |record| {
            record.checked_at = Some(now);

            Ok(())
        });

        change.await
    }

    /// Learn the manifest of an update. If the whole app goes down with it, or it does not start, it is not retried.
    async fn describe_marked(&self, seen: &Record, code: &Code) -> Result<Manifest, LookError> {
        // The mark comes after it: while other code runs in this place, a crash says nothing about the update.
        let permit = self.look_permit().await?;
        self.mark_start(&code.plugin, &code.hash).await;

        let described = self.describe(code, permit).await;

        let refused = match &described {
            Err(LookError::DoesNotStart(reason)) if reason.is_fault_of_code() => {
                Some(RefusedUpdate { hash: code.hash.clone(), version: None, reason: reason.clone() })
            }
            Ok(_) | Err(_) => None,
        };

        let noted = self.ledger.note_record(&code.plugin, |record| {
            record.starting.remove(&code.hash);

            if refused.is_some() && record.source == seen.source {
                record.refused = refused;
            }
        });

        noted.await;

        described
    }

    /// Put `update` on disk in the place of the one that waited before it.
    async fn keep_update(&self, seen: &Record, code: Code, update: Option<Update>) -> Result<(), RegistryError> {
        let folder = self.code.write().await;

        if update.is_some() {
            folder.write(&code.plugin, &code.hash, code.bundle).await.map_err(RegistryError::Code)?;
        }

        let change = self.ledger.change_record(&code.plugin, |record| {
            // The user installed something else during the download, and the update was compared with the old version.
            if record.source != seen.source || record.current.hash != seen.current.hash {
                return Err(RegistryError::Outdated(code.plugin.clone()));
            }

            record.update = update;

            Ok(())
        });

        let kept = change.await;
        self.clean(&folder).await;

        kept
    }

    /// Decide about the code the link of a plugin gave. `seen` is the record from before the download.
    async fn weigh(self: Arc<Self>, seen: Arc<Record>, code: Code) -> Result<UpdateCheck, RegistryError> {
        if let Some(check) = seen.known_code(&code) {
            // The author took back the version that waits here.
            if matches!(check, UpdateCheck::UpToDate | UpdateCheck::Refused) {
                self.keep_update(&seen, code, None).await?;
            }

            return Ok(check);
        }

        let manifest = self.describe_marked(&seen, &code).await?;
        let version = manifest.version.clone();
        let update = seen.update_to(&code, manifest);
        let check = update.as_ref().map_or(UpdateCheck::Older(version), UpdateCheck::from);
        self.keep_update(&seen, code, update).await?;

        Ok(check)
    }

    async fn apply_update(self: Arc<Self>, plugin: PluginId) -> Result<(), RegistryError> {
        let folder = self.code.write().await;

        let applied = self.ledger.change_record(&plugin, |record| {
            let update = record.update.take().ok_or_else(|| RegistryError::NoUpdate(plugin.clone()))?;

            if !update.is_ready {
                return Err(RegistryError::NeedsConsent(plugin.clone()));
            }

            record.replace(update.hash, update.manifest);

            Ok(())
        });

        applied.await?;
        self.living.close(&plugin).await;
        self.forget_error(&plugin);
        self.clean(&folder).await;

        Ok(())
    }
}

impl Registry {
    /// Plugins whose links were not asked for a day: those that are turned on and came from a link.
    #[must_use]
    pub fn due_updates(&self, now: SystemTime) -> Vec<PluginId> {
        let records = self.inner.ledger.snapshot();
        let due = records.iter().filter(|(_, record)| record.is_update_due(now));

        due.map(|(plugin, _)| plugin.clone()).collect()
    }

    /// Download what the link of `plugin` leads to and keep it aside. The plugin itself goes on as it is.
    ///
    /// `now` is noted as the time of the check, unless the server gave no answer: then the update stays due.
    ///
    /// # Errors
    ///
    /// [`RegistryError::NoLink`] for a plugin from a file, [`RegistryError::Outdated`] when the user installed another
    /// version meanwhile, [`RegistryError::Look`] when the link leads to nothing that works.
    pub async fn prepare_update(&self, plugin: &PluginId, now: SystemTime) -> Result<UpdateCheck, RegistryError> {
        let seen = self.inner.record(plugin)?;

        let InstallSource::Link(link) = &seen.source else { return Err(RegistryError::NoLink(plugin.clone())) };

        let downloaded = self.inner.download(link).await;

        if !downloaded.as_ref().is_err_and(LookError::is_unanswered) {
            self.inner.note_check(plugin, now).await?;
        }

        let code = downloaded?;

        if code.plugin != *plugin {
            return Err(LookError::OtherPlugin(code.plugin).into());
        }

        self.finish(|inner| inner.weigh(seen, code)).await
    }

    /// The user agrees to `update`, which waits because of its hosts or its code.
    ///
    /// # Errors
    ///
    /// [`RegistryError::Outdated`] when another update has taken its place.
    pub async fn agree_to_update(&self, plugin: &PluginId, update: &Update) -> Result<(), RegistryError> {
        let agreed = self.inner.ledger.change_record(plugin, |record| {
            // The same code may describe itself in another way the next time, with other hosts for example.
            let is_seen = |waiting: &Update| waiting.hash == update.hash && waiting.manifest == update.manifest;
            let waiting = record.update.as_mut().filter(|waiting| is_seen(waiting));
            let waiting = waiting.ok_or_else(|| RegistryError::Outdated(plugin.clone()))?;
            waiting.is_ready = true;

            Ok(())
        });

        agreed.await
    }

    /// Go on to the update that is ready. The plugin is stopped for that, so its screens should be closed.
    ///
    /// # Errors
    ///
    /// [`RegistryError::NoUpdate`] when none waits, [`RegistryError::NeedsConsent`] when the user has to agree first.
    pub async fn apply_update(&self, plugin: &PluginId) -> Result<(), RegistryError> {
        let plugin = plugin.clone();

        self.finish(|inner| inner.apply_update(plugin)).await
    }
}
