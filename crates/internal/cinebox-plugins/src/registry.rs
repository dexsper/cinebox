//! The installed plugins: what is known about them, which of them run, and every change of either.
//!
//! Locks are taken in this order: the folder of the code, the file with the records, the rest. None but the first is
//! held while something waits for a plugin, and none at all while something waits for the network.

mod code;
mod disk;
mod install;
mod installed;
mod ledger;
mod life;
mod living;
mod lock;
mod look;
mod records;
mod settings;
mod source;
mod sources;
mod start;
#[cfg(test)]
mod tests;
mod updates;
mod watching;

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use cinebox_net::NetConfig;
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::task::JoinError;

use crate::host::web::SharedNet;
use crate::manifest::{Language, PluginId};
use crate::package::Downloader;
use crate::runtime::{Call, CallError, Limits, StopReason};
use crate::store::{SourceId, Store, StoreError};
use code::CodeFolder;
use ledger::Ledger;
use living::Living;
use lock::FolderLock;
use records::Record;

pub use install::OldData;
pub use installed::Installed;
pub use ledger::RecordsError;
pub use look::{Candidate, LookError, Relation};
pub use records::{RefusedUpdate, Update};
pub use settings::{SettingError, SettingValue};
pub use source::InstallSource;
pub use updates::UpdateCheck;
pub use watching::{FileKey, Position, ReleaseKey};

const RECORDS_FILE: &str = "plugins.json";
const STORE_FILE: &str = "plugins.sqlite";
const CODE_FOLDER: &str = "plugins";

/// Why something could not be done with the installed plugins.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RegistryError {
    #[error("{0} is not installed")]
    NotInstalled(PluginId),

    /// What the user agreed to is not what would happen now. The user has to be asked again.
    #[error("{0} has changed in the meantime")]
    Outdated(PluginId),

    #[error("{0} was installed from a file and has no link to update from")]
    NoLink(PluginId),

    #[error("{0} has no update")]
    NoUpdate(PluginId),

    #[error("the update of {0} waits for the user")]
    NeedsConsent(PluginId),

    #[error(transparent)]
    Setting(#[from] SettingError),

    #[error(transparent)]
    Look(#[from] LookError),

    #[error("cannot store the code of the plugin")]
    Code(#[source] io::Error),

    /// Two windows with the same plugins would undo each other's changes.
    #[error("another Cinebox uses the plugins in {}", .0.display())]
    InUse(PathBuf),

    #[error("cannot use the folder {}", .path.display())]
    Folder {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error(transparent)]
    Records(#[from] RecordsError),

    #[error(transparent)]
    Store(#[from] StoreError),

    #[error("the work with the plugins stopped unexpectedly")]
    Interrupted(#[from] JoinError),
}

/// The plugins of the app. Everything the app does with them goes through here, from any thread.
///
/// Dropping it stops every plugin. Before the app exits, [`Self::close`] should come first.
pub struct Registry {
    inner: Arc<Inner>,
}

/// What the tasks that run plugins share with the [`Registry`].
struct Inner {
    /// Whoever adds or removes code holds this for writing until the records say the same.
    code: tokio::sync::RwLock<CodeFolder>,

    ledger: Ledger,

    store: Store,

    living: Arc<Living>,

    // The runtime of the app, which outlives every call.
    runtime: Handle,

    // Tests have another one, because their server is on this machine.
    downloader: fn(NetConfig) -> Downloader,

    // Tests have shorter ones, because they wait for plugins that hang.
    limits: Limits,

    // Replaced whole, as the language is, so a poisoned lock still holds valid settings.
    net: SharedNet,

    language: RwLock<Language>,

    // Entries are only put in and taken out whole, so a poisoned lock still holds a valid map.
    last_errors: Mutex<HashMap<PluginId, CallError>>,

    // Only owned, by everything that writes to the folder: the tasks of plugins go on a little after the registry.
    _lock: FolderLock,
}

impl Registry {
    /// Whether a plugin was ever installed in `folder`. Creates nothing, unlike [`Self::open`].
    #[must_use]
    pub fn is_used(folder: &Path) -> bool {
        folder.join(RECORDS_FILE).exists()
    }

    /// Use the plugins in `folder`, which must exist. Only `plugins.json`, `plugins.sqlite`, `plugins.lock` and
    /// `plugins` in it belong to the registry.
    ///
    /// Must be called on the runtime of the app: the requests of plugins run there too. Nothing of a plugin runs until
    /// it is called.
    ///
    /// # Errors
    ///
    /// [`RegistryError::InUse`] when another registry has the folder open, in this app or in another window. Records or
    /// a database that are damaged or come from a newer Cinebox. All of them are left as they are.
    pub async fn open(folder: &Path, net: NetConfig, language: Language) -> Result<Self, RegistryError> {
        Self::open_with(folder, net, language, Downloader::new, Limits::default()).await
    }

    async fn open_with(
        folder: &Path,
        net: NetConfig,
        language: Language,
        downloader: fn(NetConfig) -> Downloader,
        limits: Limits,
    ) -> Result<Self, RegistryError> {
        let lock = FolderLock::take(folder).await?;

        // Before anything is changed: without the records nobody knows which code is still in use.
        let ledger = Ledger::open(folder.join(RECORDS_FILE)).await?;
        let store = Store::open(&folder.join(STORE_FILE)).await?;

        let inner = Inner {
            code: tokio::sync::RwLock::new(CodeFolder::new(folder.join(CODE_FOLDER))),
            ledger,
            store,
            living: Arc::default(),
            runtime: Handle::current(),
            downloader,
            limits,
            net: Arc::new(RwLock::new(net)),
            language: RwLock::new(language),
            last_errors: Mutex::default(),
            _lock: lock,
        };

        inner.recover().await;

        Ok(Self { inner: Arc::new(inner) })
    }

    /// Stop every plugin for good and wait until all have ended. Calls get [`StopReason::Closed`] from then on. A
    /// plugin that does not stop within seconds is left behind and ends with the app.
    ///
    /// The app should do this before it exits: a plugin that is starting at that moment would look like one that took
    /// the app down, and would be turned off.
    pub async fn close(&self) {
        for end in self.inner.living.dismiss_all() {
            end.wait().await;
        }

        self.inner.forget_starts().await;
        self.inner.ledger.catch_up().await;
    }

    /// Everything about the installed plugins, in the order of their ids. Runs nothing and waits for nothing.
    #[must_use]
    pub fn installed(&self) -> Vec<Installed> {
        let records = self.inner.ledger.snapshot();

        records.iter().map(|(plugin, record)| self.inner.installed(plugin, record)).collect()
    }

    /// `None` when `plugin` is not installed.
    #[must_use]
    pub fn plugin(&self, plugin: &PluginId) -> Option<Installed> {
        let record = self.inner.ledger.get(plugin)?;

        Some(self.inner.installed(plugin, &record))
    }

    /// Let `plugin` run. Whatever had stopped it is forgotten if it was turned off before.
    pub async fn turn_on(&self, plugin: &PluginId) -> Result<(), RegistryError> {
        let turned_on = self.inner.ledger.change_record(plugin, |record| {
            record.is_on = true;
            record.off_reason = None;

            Ok(())
        });

        turned_on.await
    }

    /// Stop `plugin` and refuse calls to it. Its code, storage and settings stay.
    pub async fn turn_off(&self, plugin: &PluginId) -> Result<(), RegistryError> {
        let plugin = plugin.clone();

        let work = self.finish(|inner| async move {
            inner.turn_off(&plugin).await?;
            inner.forget_error(&plugin);

            Ok(())
        });

        work.await
    }

    /// Fill in one setting. An empty text clears it. A plugin that runs gets the value at once.
    pub async fn set_setting(&self, plugin: &PluginId, key: &str, value: SettingValue) -> Result<(), RegistryError> {
        let (plugin, key) = (plugin.clone(), key.to_owned());

        self.finish(|inner| inner.set_setting(plugin, key, value)).await
    }

    /// The language plugins see and write in from now on.
    pub fn set_language(&self, language: Language) {
        *self.inner.language.write().unwrap_or_else(PoisonError::into_inner) = language;

        for plugin in self.inner.living.plugins() {
            self.inner.reconfigure(&plugin);
        }
    }

    /// The network settings of the app for every request from now on.
    pub fn set_network(&self, net: NetConfig) {
        *self.inner.net.write().unwrap_or_else(PoisonError::into_inner) = net;
    }

    /// Ask `plugin` to do something, and start it first if it does not run.
    ///
    /// The timeout of `call` begins once the plugin has started. Dropping the future cancels the call, not the start.
    ///
    /// # Errors
    ///
    /// [`CallError::Unavailable`] when the plugin is off or not installed. [`CallError::Stopped`] with
    /// [`StopReason::Closed`] when it was turned off, removed or updated while it was busy with the call.
    pub async fn call(&self, plugin: &PluginId, call: &Call) -> Result<Value, CallError> {
        let outcome = self.inner.call(plugin, call).await;

        if let Err(error) = &outcome {
            self.inner.remember_error(plugin, error);
        }

        outcome
    }

    /// The source `title` was last played from. `title` is any text that names it for good.
    pub async fn last_source(&self, title: &str) -> Result<Option<SourceId>, StoreError> {
        self.inner.store.last_source(title).await
    }

    pub async fn set_last_source(&self, title: &str, last: &SourceId) -> Result<(), StoreError> {
        self.inner.store.set_last_source(title, last).await
    }

    /// The user went on to something that is not a plugin.
    pub async fn forget_last_source(&self, title: &str) -> Result<(), StoreError> {
        self.inner.store.forget_last_source(title).await
    }

    /// Carries `work` out on a task of its own, so a caller that gives up does not leave it half done.
    async fn finish<T, F>(&self, work: impl FnOnce(Arc<Inner>) -> F) -> Result<T, RegistryError>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, RegistryError>> + Send + 'static,
    {
        self.inner.runtime.spawn(work(Arc::clone(&self.inner))).await?
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        // The tasks of the plugins hold `Inner` themselves, so they would never end on their own.
        drop(self.inner.living.dismiss_all());
    }
}

impl fmt::Debug for Registry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let records = self.inner.ledger.snapshot();

        formatter.debug_struct("Registry").field("plugins", &records.keys()).finish_non_exhaustive()
    }
}

impl Inner {
    fn record(&self, plugin: &PluginId) -> Result<Arc<Record>, RegistryError> {
        self.ledger.get(plugin).ok_or_else(|| RegistryError::NotInstalled(plugin.clone()))
    }

    fn installed(&self, plugin: &PluginId, record: &Arc<Record>) -> Installed {
        Installed {
            record: Arc::clone(record),
            stop_reason: record.off_reason.clone().or_else(|| self.living.stop_reason(plugin)),
            last_error: self.last_errors().get(plugin).cloned(),
        }
    }

    /// Remove the code nobody needs any more. Whoever holds `folder` must have no code on the way there.
    async fn clean(&self, folder: &CodeFolder) {
        // While the records on disk are older, the code they mention may be needed again after a crash.
        if let Some(records) = self.ledger.on_disk().await {
            folder.clean(records).await;
        }
    }

    async fn turn_off(&self, plugin: &PluginId) -> Result<(), RegistryError> {
        let turned_off = self.ledger.change_record(plugin, |record| {
            record.is_on = false;
            record.off_reason = None;

            Ok(())
        });

        // In this order, or a call could start the plugin again right after it was stopped.
        turned_off.await?;
        self.living.close(plugin).await;

        Ok(())
    }

    async fn set_setting(
        self: Arc<Self>,
        plugin: PluginId,
        key: String,
        value: SettingValue,
    ) -> Result<(), RegistryError> {
        self.ledger.change_record(&plugin, |record| Ok(record.set_setting(&key, value)?)).await?;
        self.reconfigure(&plugin);

        Ok(())
    }

    fn net(&self) -> NetConfig {
        self.net.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn language(&self) -> Language {
        *self.language.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn last_errors(&self) -> MutexGuard<'_, HashMap<PluginId, CallError>> {
        self.last_errors.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn remember_error(&self, plugin: &PluginId, error: &CallError) {
        // The user did these two, the plugin is not to blame.
        if matches!(error, CallError::Unavailable | CallError::Stopped(StopReason::Closed)) {
            return;
        }

        self.last_errors().insert(plugin.clone(), error.clone());
    }

    fn forget_error(&self, plugin: &PluginId) {
        self.last_errors().remove(plugin);
    }
}
