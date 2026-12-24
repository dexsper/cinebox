//! What was watched and where it was left, on its way to the databases.

use std::error::Error;
use std::sync::Arc;

use cinebox_core::{Store, WatchHistoryEntry, WatchKey};
use cinebox_plugins::{FileKey, Position, Registry};
use egui_async::bind::ASYNC_RUNTIME;
use tokio::task::JoinHandle;
use tracing::warn;

use super::save_queue::{Save, SaveQueue};
use crate::title::PluginCard;

/// For `cinebox.sqlite`, which has every title of TMDB, whatever it was played from.
#[derive(Debug, Clone)]
pub(crate) enum TitleWrite {
    /// In seconds, in the timeline that torrents and plugins share.
    Place { key: WatchKey, time: f64, duration: f64 },

    /// `hash` is the torrent that was played, if it was one.
    History { entry: WatchHistoryEntry, hash: Option<String> },

    /// Of a video without a place: see [`Store::note_watched`].
    HistoryWithoutPlace(WatchHistoryEntry),

    /// The seconds that TorrServer is told of a file, so that the sync does not take them back in.
    SentPlace { hash: String, file_id: i32, time: f64 },
}

/// For `plugins.sqlite`: what only a plugin can name.
#[derive(Debug, Clone)]
pub(crate) enum PluginWrite {
    Place { key: FileKey, position: Position },
    History(PluginCard),
}

#[derive(Debug, Clone)]
pub(crate) enum WatchWrite {
    Title(TitleWrite),
    Plugin(PluginWrite),
}

/// One queue for each database, so that nobody who needs only one of them waits for the other. A clone shares both.
#[derive(Debug, Clone, Default)]
pub(crate) struct WatchSaves {
    titles: SaveQueue<TitleWrite>,
    plugins: SaveQueue<PluginWrite>,
}

impl TitleWrite {
    /// The title that this puts on top of the history. `None` for a place.
    pub(crate) fn watched(&self) -> Option<&WatchHistoryEntry> {
        match self {
            Self::History { entry, .. } | Self::HistoryWithoutPlace(entry) => Some(entry),
            Self::Place { .. } | Self::SentPlace { .. } => None,
        }
    }
}

impl PluginWrite {
    /// The card that this puts on top of the history. `None` for a place.
    pub(crate) fn watched(&self) -> Option<&PluginCard> {
        match self {
            Self::History(card) => Some(card),
            Self::Place { .. } => None,
        }
    }
}

impl Save for TitleWrite {
    type Disk = Store;

    async fn save(&self, db: &Store) {
        match self {
            Self::Place { key, time, duration } => {
                if let Err(error) = db.upsert_watch_timeline(*key, *time, *duration).await {
                    warn!(%error, "failed to save watch timeline");
                }
            }
            Self::History { entry, hash } => {
                if let Err(error) = db.upsert_watch_history(entry, hash.as_deref()).await {
                    warn!(%error, "failed to save watch history");
                }
            }
            Self::HistoryWithoutPlace(entry) => {
                if let Err(error) = db.note_watched(entry).await {
                    warn!(%error, "failed to save watch history");
                }
            }
            Self::SentPlace { hash, file_id, time } => {
                if let Err(error) = db.put_viewed_seen(hash, *file_id, *time).await {
                    warn!(%error, "failed to record the sent server position");
                }
            }
        }
    }
}

impl Save for PluginWrite {
    type Disk = Registry;

    async fn save(&self, registry: &Registry) {
        match self {
            Self::Place { key, position } => {
                if let Err(error) = registry.set_position(key, *position).await {
                    let error: &dyn Error = &error;
                    warn!(error, "failed to save the position of a plugin's file");
                }
            }
            Self::History(card) => {
                if let Err(error) = registry.note_watched(&card.plugin, &card.to_card()).await {
                    let error: &dyn Error = &error;
                    warn!(error, plugin = %card.plugin, "failed to save that a plugin's card was watched");
                }
            }
        }
    }
}

/// The queue, if it could take `write`.
fn push_to<'queue, T: Save>(
    queue: &'queue SaveQueue<T>,
    disk: Option<&Arc<T::Disk>>,
    write: T,
) -> Option<&'queue SaveQueue<T>> {
    queue.push(disk?, write);

    Some(queue)
}

impl WatchSaves {
    /// Does not wait for the disk. The handle ends once the databases that got any of `writes` have nothing left to save.
    /// `None` when none of `writes` has an open database to go to.
    pub(crate) fn push(
        &self,
        writes: impl IntoIterator<Item = WatchWrite>,
        db: Option<&Arc<Store>>,
        registry: Option<&Arc<Registry>>,
    ) -> Option<JoinHandle<()>> {
        let mut titles = None;
        let mut plugins = None;

        for write in writes {
            match write {
                WatchWrite::Title(write) => titles = push_to(&self.titles, db, write).or(titles),
                WatchWrite::Plugin(write) => plugins = push_to(&self.plugins, registry, write).or(plugins),
            }
        }

        if titles.is_none() && plugins.is_none() {
            return None;
        }

        let (titles, plugins) = (titles.cloned(), plugins.cloned());

        Some(ASYNC_RUNTIME.spawn(async move {
            if let Some(titles) = titles {
                titles.finish().await;
            }

            if let Some(plugins) = plugins {
                plugins.finish().await;
            }
        }))
    }

    /// What the history of titles may not have on the disk yet, the oldest first.
    pub(crate) fn unsaved_titles(&self) -> Vec<TitleWrite> {
        self.titles.all(|write| write.watched().is_some())
    }

    /// What the history of cards may not have on the disk yet, the oldest first.
    pub(crate) fn unsaved_cards(&self) -> Vec<PluginWrite> {
        self.plugins.all(|write| write.watched().is_some())
    }

    /// Ends once nothing is left to save in either database.
    pub(crate) async fn finish(&self) {
        self.titles.finish().await;
        self.plugins.finish().await;
    }

    /// As if the disk was busy with `write` until [`Self::go_on`].
    #[cfg(test)]
    pub(crate) fn stuck_at(write: WatchWrite) -> Self {
        match write {
            WatchWrite::Title(write) => Self { titles: SaveQueue::stuck_at(write), ..Self::default() },
            WatchWrite::Plugin(write) => Self { plugins: SaveQueue::stuck_at(write), ..Self::default() },
        }
    }

    #[cfg(test)]
    pub(crate) fn go_on(&self, db: &Arc<Store>, registry: &Arc<Registry>) {
        self.titles.go_on(db);
        self.plugins.go_on(registry);
    }
}
