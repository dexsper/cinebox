//! What was watched from plugins: where each file was left and how each release is played. A removed plugin keeps it.

use std::collections::HashMap;
use std::fmt;
use std::time::Duration;

use super::Registry;
use crate::store::{SourceId, StoreError};

/// A file in a release. `card` is any text that names the title for good.
#[derive(Clone, PartialEq, Eq)]
pub struct FileKey {
    pub source: SourceId,
    pub card: String,
    pub file: String,
}

/// A release of a title. `card` is any text that names the title for good.
#[derive(Clone, PartialEq, Eq)]
pub struct ReleaseKey {
    pub source: SourceId,
    pub card: String,
    pub release: String,
}

/// Where a file was left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub time: Duration,
    pub duration: Duration,
}

impl fmt::Debug for FileKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The others say what the user watches, and an id of a plugin may be an address with a token.
        formatter.debug_struct("FileKey").field("source", &self.source).finish_non_exhaustive()
    }
}

impl fmt::Debug for ReleaseKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // As in `FileKey`.
        formatter.debug_struct("ReleaseKey").field("source", &self.source).finish_non_exhaustive()
    }
}

impl Registry {
    /// Where the files of `card` were left, by the id of the file.
    pub async fn positions(&self, source: &SourceId, card: &str) -> Result<HashMap<String, Position>, StoreError> {
        self.inner.store.positions(source, card).await
    }

    pub async fn set_position(&self, key: &FileKey, position: Position) -> Result<(), StoreError> {
        self.inner.store.set_position(key, position).await
    }

    /// The JSON text given to [`Self::set_playback_prefs`].
    pub async fn playback_prefs(&self, key: &ReleaseKey) -> Result<Option<String>, StoreError> {
        self.inner.store.playback_prefs(key).await
    }

    pub async fn set_playback_prefs(&self, key: &ReleaseKey, prefs: &str) -> Result<(), StoreError> {
        self.inner.store.set_playback_prefs(key, prefs).await
    }
}
