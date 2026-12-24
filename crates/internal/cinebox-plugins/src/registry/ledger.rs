//! `plugins.json`: the records of all plugins, in memory and on disk.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::records::{Record, Records};
use super::{RegistryError, disk};
use crate::manifest::PluginId;

/// Grows with every change that an older Cinebox could misread.
const FORMAT: u32 = 1;

/// Why the list of installed plugins cannot be used. The file is left as it is.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RecordsError {
    #[error("cannot read {}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("cannot write {}", .path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("{} is damaged", .path.display())]
    Damaged {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("{} was written by a newer Cinebox", .path.display())]
    Newer { path: PathBuf },
}

#[derive(Serialize)]
struct Written<'records> {
    format: u32,
    plugins: BTreeMap<&'records PluginId, &'records Record>,
}

#[derive(Deserialize)]
struct Head {
    format: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    #[serde(rename = "format")]
    _format: IgnoredAny,

    plugins: BTreeMap<PluginId, Record>,
}

#[derive(Debug)]
struct RecordsFile {
    path: PathBuf,

    /// Whether something in memory is not here yet.
    is_behind: bool,
}

/// All records. What is in memory is on disk too, or gets there later: see [`Ledger::note`].
#[derive(Debug)]
pub(super) struct Ledger {
    // Held while a change is made and written, so changes follow one another.
    file: Arc<Mutex<RecordsFile>>,

    memory: Arc<Memory>,
}

/// The records in memory.
#[derive(Debug)]
struct Memory {
    // Replaced whole, so a poisoned lock still holds valid records.
    records: RwLock<Arc<Records>>,

    /// How many times they were replaced.
    revision: AtomicU64,
}

impl RecordsFile {
    fn write(&mut self, records: &Records) -> io::Result<()> {
        let plugins = records.iter().map(|(plugin, record)| (plugin, Arc::as_ref(record))).collect();
        let json = serde_json::to_vec_pretty(&Written { format: FORMAT, plugins })?;
        disk::replace(&self.path, &json)?;
        self.is_behind = false;

        Ok(())
    }
}

impl Memory {
    fn replace(&self, next: Arc<Records>) {
        *self.records.write().unwrap_or_else(PoisonError::into_inner) = next;

        // Last: whoever sees the new number sees the new records too.
        self.revision.fetch_add(1, Ordering::SeqCst);
    }
}

impl Ledger {
    /// A file that is not there means that nothing is installed yet.
    pub(super) async fn open(path: PathBuf) -> Result<Self, RecordsError> {
        let json = read(path.clone()).await.map_err(|source| RecordsError::Read { path: path.clone(), source })?;
        let records = json.map(|json| parse(&json, &path)).transpose()?;

        // Only now: a draft next to records that cannot be read may be the best that is left of them.
        let file = path.clone();
        let cleaned = disk::off_thread(move || disk::remove_draft(&file));

        if let Err(error) = cleaned.await {
            tracing::warn!(%error, "cannot remove what an interrupted write of the records left");
        }

        let records = RwLock::new(Arc::new(records.unwrap_or_default()));

        Ok(Self {
            file: Arc::new(Mutex::new(RecordsFile { path, is_behind: false })),
            memory: Arc::new(Memory { records, revision: AtomicU64::default() }),
        })
    }

    /// The records as they are now. Later changes do not show in it.
    pub(super) fn snapshot(&self) -> Arc<Records> {
        Arc::clone(&self.memory.records.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Another number after every change of the records. Takes no lock.
    pub(super) fn revision(&self) -> u64 {
        self.memory.revision.load(Ordering::SeqCst)
    }

    /// The records with every change that has begun already.
    pub(super) async fn latest(&self) -> Arc<Records> {
        let _file = self.file.lock().await;

        self.snapshot()
    }

    /// `None` while they are older than the records in memory: see [`Self::note`].
    pub(super) async fn on_disk(&self) -> Option<Arc<Records>> {
        let file = self.file.lock().await;

        (!file.is_behind).then(|| self.snapshot())
    }

    pub(super) fn get(&self, plugin: &PluginId) -> Option<Arc<Record>> {
        self.snapshot().get(plugin).cloned()
    }

    /// Carry out `edit` and write the records. After an error nothing has changed, neither here nor on disk.
    pub(super) async fn change<T>(
        &self,
        edit: impl FnOnce(&mut Records) -> Result<T, RegistryError>,
    ) -> Result<T, RegistryError> {
        let mut file = Arc::clone(&self.file).lock_owned().await;
        let mut next = Records::clone(&self.snapshot());
        let outcome = edit(&mut next)?;

        let path = file.path.clone();
        let memory = Arc::clone(&self.memory);

        // Both steps are in the job, because it ends even when the caller is gone: the file never gets ahead of the
        // memory.
        let written = disk::off_thread(move || {
            file.write(&next)?;
            memory.replace(Arc::new(next));

            Ok(())
        });

        written.await.map_err(|source| RecordsError::Write { path, source })?;

        Ok(outcome)
    }

    pub(super) async fn change_record<T>(
        &self,
        plugin: &PluginId,
        edit: impl FnOnce(&mut Record) -> Result<T, RegistryError>,
    ) -> Result<T, RegistryError> {
        let change = self.change(|records| {
            let record = records.get_mut(plugin).ok_or_else(|| RegistryError::NotInstalled(plugin.clone()))?;

            edit(Arc::make_mut(record))
        });

        change.await
    }

    /// Carry out `edit`, which tells what has already happened. If it cannot be written, it stays in memory all the
    /// same, and goes to disk with the next change or with [`Self::catch_up`].
    pub(super) async fn note<T>(&self, edit: impl FnOnce(&mut Records) -> T) -> T {
        let file = Arc::clone(&self.file).lock_owned().await;
        let mut next = Records::clone(&self.snapshot());
        let outcome = edit(&mut next);
        let next = Arc::new(next);
        self.memory.replace(Arc::clone(&next));

        write_behind(file, next).await;

        outcome
    }

    /// `None` when `plugin` is not installed any more.
    pub(super) async fn note_record<T>(&self, plugin: &PluginId, edit: impl FnOnce(&mut Record) -> T) -> Option<T> {
        self.note(|records| records.get_mut(plugin).map(|record| edit(Arc::make_mut(record)))).await
    }

    /// Write once more what [`Self::note`] could not.
    pub(super) async fn catch_up(&self) {
        let file = Arc::clone(&self.file).lock_owned().await;

        if file.is_behind {
            write_behind(file, self.snapshot()).await;
        }
    }
}

async fn write_behind(mut file: OwnedMutexGuard<RecordsFile>, records: Arc<Records>) {
    // Only a write that succeeds takes this back.
    file.is_behind = true;

    if let Err(error) = disk::off_thread(move || file.write(&records)).await {
        tracing::warn!(%error, "cannot write the records of the plugins, they go to disk with the next change");
    }
}

/// `None` when there is no file.
async fn read(path: PathBuf) -> io::Result<Option<Vec<u8>>> {
    let contents = disk::off_thread(move || match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        contents => contents.map(Some),
    });

    contents.await
}

fn parse(json: &[u8], path: &Path) -> Result<Records, RecordsError> {
    let damaged = |source| RecordsError::Damaged { path: path.to_owned(), source };
    let head: Head = serde_json::from_slice(json).map_err(damaged)?;

    if head.format > FORMAT {
        return Err(RecordsError::Newer { path: path.to_owned() });
    }

    let stored: Stored = serde_json::from_slice(json).map_err(damaged)?;

    Ok(stored.plugins.into_iter().map(|(plugin, record)| (plugin, Arc::new(record))).collect())
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::test_folder::TestFolder;

    struct Folder(TestFolder);

    impl Folder {
        fn new(test: &str) -> Self {
            Self(TestFolder::new(test))
        }

        fn records(&self) -> PathBuf {
            self.0.path().join("plugins.json")
        }

        fn written(&self) -> Value {
            serde_json::from_slice(&fs::read(self.records()).unwrap()).unwrap()
        }

        /// A folder in the place of the file makes every write fail.
        fn block_writes(&self) {
            fs::remove_file(self.records()).unwrap();
            fs::create_dir(self.records()).unwrap();
        }

        fn unblock_writes(&self) {
            fs::remove_dir(self.records()).unwrap();
        }

        async fn open_with(&self, contents: &str) -> Result<Ledger, RecordsError> {
            fs::write(self.records(), contents).unwrap();

            Ledger::open(self.records()).await
        }
    }

    fn release(digit: &str, version: &str) -> Value {
        let manifest = json!({
            "id": "a.a", "name": "A", "version": version, "hosts": ["a.com"], "sections": [], "sources": [],
            "search": [], "settings": [{ "key": "token", "title": "Token", "kind": "secret" }], "warnings": [],
        });

        json!({
            "hash": digit.repeat(64), "manifest": manifest, "hosts": ["a.com"], "settings": { "token": "hunter2" },
        })
    }

    fn full() -> Value {
        let manifest = &release("c", "1.2.0")["manifest"];
        let update = json!({ "hash": "c".repeat(64), "manifest": manifest, "is_ready": false });
        let refused = json!({ "hash": "d".repeat(64), "version": "1.1.1", "reason": "too_slow" });

        json!({ "format": 1, "plugins": { "a.a": {
            "source": { "link": "https://a.com/index.ts" }, "is_on": false, "off_reason": "app_crashed",
            "current": release("a", "1.1.0"), "previous": release("b", "1.0.0"), "update": update, "refused": refused,
            "starting": ["a".repeat(64)], "checked_at": { "secs_since_epoch": 1, "nanos_since_epoch": 0 },
        } } })
    }

    fn plugin() -> PluginId {
        PluginId::parse("a.a").unwrap()
    }

    #[tokio::test]
    async fn everything_is_written_back_as_it_was_read() {
        let folder = Folder::new("round-trip");
        let ledger = folder.open_with(&full().to_string()).await.unwrap();

        ledger.change(|_| Ok(())).await.unwrap();

        assert_eq!(folder.written(), full());
        assert_eq!(*Ledger::open(folder.records()).await.unwrap().snapshot(), *ledger.snapshot());
    }

    #[tokio::test]
    async fn records_that_cannot_be_read_stay_as_they_are() {
        let folder = Folder::new("unreadable");
        let mut with_unknown_field = full();
        with_unknown_field["plugins"]["a.a"]["pinned"] = json!(true);
        let mut with_path = full();
        with_path["plugins"]["a.a"]["current"]["hash"] = json!("../../settings");

        for damaged in ["", "{\"format\": 1", &with_unknown_field.to_string(), &with_path.to_string()] {
            assert!(matches!(folder.open_with(damaged).await, Err(RecordsError::Damaged { .. })), "{damaged}");
            assert_eq!(fs::read_to_string(folder.records()).unwrap(), damaged);
        }

        let newer = r#"{ "format": 2, "plugins": [] }"#;

        assert!(matches!(folder.open_with(newer).await, Err(RecordsError::Newer { .. })));
        assert_eq!(fs::read_to_string(folder.records()).unwrap(), newer);
    }

    #[tokio::test]
    async fn a_change_that_fails_changes_nothing() {
        let folder = Folder::new("failure");
        let ledger = folder.open_with(&full().to_string()).await.unwrap();
        let before = ledger.snapshot();
        let plugin = plugin();

        let refused = ledger.change(|records| {
            records.clear();

            Err::<(), _>(RegistryError::NotInstalled(plugin.clone()))
        });

        assert!(matches!(refused.await, Err(RegistryError::NotInstalled(_))));

        folder.block_writes();

        let unwritten = ledger.change_record(&plugin, |record| {
            record.is_on = true;

            Ok(())
        });

        assert!(matches!(unwritten.await, Err(RegistryError::Records(RecordsError::Write { .. }))));
        assert_eq!(*ledger.snapshot(), *before);
    }

    #[tokio::test]
    async fn only_a_change_gives_a_new_revision() {
        let folder = Folder::new("revision");
        let ledger = folder.open_with(&full().to_string()).await.unwrap();
        let opened = ledger.revision();

        ledger.change(|_| Err::<(), _>(RegistryError::NotInstalled(plugin()))).await.unwrap_err();
        let refused = ledger.revision();
        ledger.change_record(&plugin(), |_| Ok(())).await.unwrap();
        let changed = ledger.revision();
        ledger.note_record(&plugin(), |record| record.is_on = true).await.unwrap();

        assert_eq!(refused, opened);
        assert_ne!(changed, refused);
        assert_ne!(ledger.revision(), changed);
    }

    /// The ledger with a plugin that was turned on while nothing could be written.
    async fn behind(folder: &Folder) -> Ledger {
        let ledger = folder.open_with(&full().to_string()).await.unwrap();
        folder.block_writes();
        ledger.note_record(&plugin(), |record| record.is_on = true).await.unwrap();
        folder.unblock_writes();

        assert!(ledger.get(&plugin()).unwrap().is_on && !folder.records().exists());

        ledger
    }

    #[tokio::test]
    async fn what_could_not_be_noted_goes_to_disk_with_the_next_change() {
        let folder = Folder::new("next-change");
        let ledger = behind(&folder).await;

        ledger.change(|_| Ok(())).await.unwrap();

        assert_eq!(folder.written()["plugins"]["a.a"]["is_on"], json!(true));
    }

    #[tokio::test]
    async fn what_could_not_be_noted_is_written_when_the_ledger_catches_up() {
        let folder = Folder::new("catch-up");
        let ledger = behind(&folder).await;

        ledger.catch_up().await;

        assert_eq!(folder.written()["plugins"]["a.a"]["is_on"], json!(true));
    }

    #[tokio::test]
    async fn an_interrupted_write_leaves_nothing_behind() {
        let folder = Folder::new("draft");
        let draft = folder.0.path().join("plugins.json.tmp");
        fs::write(&draft, "{").unwrap();

        let ledger = folder.open_with(&full().to_string()).await.unwrap();

        assert!(ledger.get(&plugin()).is_some());
        assert!(!draft.exists());
    }
}
