//! `plugins/<id>/<hash>/`: the code of the plugins, each version in a folder of its own.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::disk;
use super::records::{Record, Records};
use crate::bundle::Bundle;
use crate::manifest::PluginId;

const BUNDLE_FILE: &str = "bundle.json";
const HASH_LEN: usize = 64;

/// Names one version of the code by what is in it. Also the name of its folder, so it holds nothing but hex digits.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(super) struct CodeHash(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a hash of code")]
pub(super) struct InvalidCodeHash(String);

/// Code as it was found on disk. Its sources are always the ones its hash names.
pub(super) enum StoredCode {
    Ready(Bundle),

    /// The compiled part is damaged or comes from another version of the app.
    Outdated(Bundle),
}

/// The folder `plugins`.
#[derive(Debug)]
pub(super) struct CodeFolder {
    root: PathBuf,
}

impl CodeHash {
    pub(super) fn of(bundle: &Bundle) -> Self {
        Self(bundle.hash())
    }

    fn parse(name: &str) -> Option<Self> {
        let is_digit = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
        let is_hash = name.len() == HASH_LEN && name.bytes().all(is_digit);

        is_hash.then(|| Self(name.to_owned()))
    }
}

impl TryFrom<String> for CodeHash {
    type Error = InvalidCodeHash;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::parse(&name).ok_or(InvalidCodeHash(name))
    }
}

impl From<CodeHash> for String {
    fn from(hash: CodeHash) -> Self {
        hash.0
    }
}

impl CodeFolder {
    pub(super) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn file_of(&self, plugin: &PluginId, hash: &CodeHash) -> PathBuf {
        self.root.join(plugin.as_str()).join(&hash.0).join(BUNDLE_FILE)
    }

    pub(super) async fn write(&self, plugin: &PluginId, hash: &CodeHash, bundle: Arc<Bundle>) -> io::Result<()> {
        let file = self.file_of(plugin, hash);

        disk::off_thread(move || disk::replace(&file, &serde_json::to_vec(&*bundle)?)).await
    }

    /// Fails also when the file holds other sources than `hash` names.
    pub(super) async fn read(&self, plugin: &PluginId, hash: &CodeHash) -> io::Result<StoredCode> {
        let file = self.file_of(plugin, hash);
        let hash = hash.clone();

        let read = disk::off_thread(move || {
            let bundle: Bundle = serde_json::from_slice(&fs::read(file)?)?;

            if CodeHash::of(&bundle) != hash {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "the code does not match its hash"));
            }

            Ok(if bundle.is_fresh() { StoredCode::Ready(bundle) } else { StoredCode::Outdated(bundle) })
        });

        read.await
    }

    /// Remove the code no record mentions, and what interrupted writes left.
    ///
    /// Must not run while code is on disk that is about to be mentioned.
    pub(super) async fn clean(&self, records: Arc<Records>) {
        let root = self.root.clone();
        let cleaned = disk::off_thread(move || remove_unused(&root, &records)).await;

        if let Err(error) = cleaned {
            tracing::warn!(%error, "cannot remove old code of plugins, it stays until the next time");
        }
    }
}

/// The folders in `folder` whose names `parse` knows. The rest was put there by somebody else and is left alone.
fn own_entries<T>(folder: &Path, parse: impl Fn(&str) -> Option<T>) -> io::Result<Vec<(T, PathBuf)>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };

    let mut own = Vec::new();

    for entry in entries {
        let entry = entry?;

        if !entry.file_type()?.is_dir() {
            continue;
        }

        if let Some(name) = entry.file_name().to_str().and_then(&parse) {
            own.push((name, entry.path()));
        }
    }

    Ok(own)
}

fn remove_unused(root: &Path, records: &Records) -> io::Result<()> {
    for (plugin, folder) in own_entries(root, PluginId::parse)? {
        let record = records.get(&plugin);
        let used: BTreeSet<&CodeHash> = record.into_iter().flat_map(|record| Record::hashes(record)).collect();

        for (hash, code) in own_entries(&folder, CodeHash::parse)? {
            if used.contains(&hash) {
                disk::remove_draft(&code.join(BUNDLE_FILE))?;
            } else {
                fs::remove_dir_all(code)?;
            }
        }

        if record.is_none() {
            remove_empty(&folder)?;
        }
    }

    Ok(())
}

fn remove_empty(folder: &Path) -> io::Result<()> {
    match fs::remove_dir(folder) {
        Err(error) if error.kind() != io::ErrorKind::DirectoryNotEmpty => Err(error),
        Ok(()) | Err(_) => Ok(()),
    }
}
