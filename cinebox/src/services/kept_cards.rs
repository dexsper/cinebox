//! What the user keeps of the cards of plugins, on its way from and to `plugins.sqlite`. In between, the marks are in
//! the [`Library`](super::library::Library) next to those of TMDB titles.

use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use cinebox_core::{LibraryMark, ListStatus};
use cinebox_plugins::{CardMark, ListedCard, Registry, StoreError, WatchedCard};
use egui_async::Bind;
use tokio::time::sleep;
use tracing::warn;

use super::library::CardEntry;
use super::save_queue::{Save, SaveQueue};
use crate::title::{PluginCard, TitleId, TitleRef};

/// The waits before the disk is read again after a failure. What held it may let it go by then.
const RETRY_DELAYS: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30)];

/// What the disk has of the cards of plugins.
#[derive(Debug)]
pub(crate) struct StoredCards {
    /// The last changed first.
    pub marked: Vec<CardEntry>,

    pub watched: Vec<TitleId>,
}

#[derive(Debug, Default)]
pub(crate) struct KeptCards {
    reading: Reading,
    marks: SaveQueue<MarkWrite>,
}

/// The disk is read once, as soon as the plugins are open.
#[derive(Debug, Default)]
enum Reading {
    #[default]
    Ahead,

    /// Goes on for as long as [`RETRY_DELAYS`] allow.
    Running(Bind<StoredCards, StoreError>),

    Failed,
    Done,
}

/// All that the user has set on a card.
#[derive(Debug, Clone)]
struct MarkWrite {
    card: PluginCard,
    mark: LibraryMark,
}

impl KeptCards {
    /// Once a frame. Gives what the disk has when it has been read, and nothing before and after that.
    pub(crate) fn poll(&mut self, registry: Option<&Arc<Registry>>) -> Option<StoredCards> {
        let reading = match &mut self.reading {
            Reading::Running(reading) => reading,
            Reading::Failed | Reading::Done => return None,
            Reading::Ahead => {
                let registry = registry?;
                let mut reading = Bind::new(true);
                reading.request(read_patiently(Arc::clone(registry)));
                self.reading = Reading::Running(reading);
                return None;
            }
        };

        match reading.take()? {
            Ok(stored) => {
                self.reading = Reading::Done;
                Some(stored)
            }
            // Nothing is written until then, or a mark that was not read would be lost.
            Err(error) => {
                let error: &dyn Error = &error;
                warn!(error, "failed to read the marks of plugin cards, the next change of one tries again");
                self.reading = Reading::Failed;
                None
            }
        }
    }

    /// Reads the disk once more if that has failed.
    pub(crate) fn retry(&mut self) {
        if matches!(self.reading, Reading::Failed) {
            self.reading = Reading::Ahead;
        }
    }

    /// Replaces the mark on the disk, without waiting for it.
    pub(crate) fn save_mark(&self, registry: &Arc<Registry>, card: PluginCard, mark: LibraryMark) {
        self.marks.push(registry, MarkWrite { card, mark });
    }

    /// Ends once every mark given until then is on the disk or has failed to get there.
    pub(crate) async fn finish(&self) {
        self.marks.finish().await;
    }
}

impl Save for MarkWrite {
    type Disk = Registry;

    async fn save(&self, registry: &Registry) {
        let Self { card, mark } = self;
        let status = mark.status.map(|status| status.as_key().to_owned());
        let mark = CardMark { status, is_liked: mark.liked };

        if let Err(error) = registry.set_card_mark(&card.plugin, &card.to_card(), &mark).await {
            let error: &dyn Error = &error;
            warn!(error, plugin = %card.plugin, "failed to save the mark of a plugin's card");
        }
    }
}

fn entry(listed: ListedCard) -> Option<CardEntry> {
    let ListedCard { plugin, card, mark, updated_at } = listed;
    let card = PluginCard::new(plugin, card)?;
    let status = mark.status.as_deref().and_then(ListStatus::from_key);

    Some(CardEntry { card, mark: LibraryMark { status, liked: mark.is_liked }, updated_at })
}

fn title(watched: &WatchedCard) -> TitleId {
    TitleId::from(TitleRef::of_card(&watched.plugin, &watched.card.id))
}

pub(crate) async fn read(registry: &Registry) -> Result<StoredCards, StoreError> {
    let marked = registry.listed_cards().await?;

    // The marks are not worth less without it.
    let watched = registry.watched_cards(usize::MAX).await.unwrap_or_else(|error| {
        let error: &dyn Error = &error;
        warn!(error, "failed to read which plugin cards were watched");
        Vec::new()
    });

    Ok(StoredCards {
        marked: marked.into_iter().filter_map(entry).collect(),
        watched: watched.iter().map(title).collect(),
    })
}

async fn read_patiently(registry: Arc<Registry>) -> Result<StoredCards, StoreError> {
    with_retries(&RETRY_DELAYS, || read(&registry)).await
}

/// Ends with the last error after one try more than there are `delays`.
async fn with_retries<T, F>(delays: &[Duration], attempt: impl Fn() -> F) -> Result<T, StoreError>
where
    F: Future<Output = Result<T, StoreError>>,
{
    for delay in delays {
        match attempt().await {
            Ok(value) => return Ok(value),
            Err(error) => {
                let error: &dyn Error = &error;
                warn!(error, ?delay, "failed to read the marks of plugin cards, there is another try after the delay");
            }
        }

        sleep(*delay).await;
    }

    attempt().await
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::services::db_block_on;

    /// Reads that fail until the one with the number `good`, and how many there were.
    fn read_until(good: u32) -> (Result<u32, StoreError>, u32) {
        let tries = Cell::new(0);
        let attempt = async || {
            tries.set(tries.get() + 1);

            if tries.get() == good { Ok(good) } else { Err(StoreError::TmdbCard) }
        };

        let result = db_block_on(with_retries(&[Duration::ZERO; 3], attempt));

        (result, tries.get())
    }

    #[test]
    fn a_failed_read_is_tried_again() {
        let (result, tries) = read_until(3);

        assert_eq!(result.unwrap(), 3);
        assert_eq!(tries, 3);
    }

    #[test]
    fn reading_is_given_up_after_a_few_tries() {
        let (result, tries) = read_until(100);

        assert!(result.is_err());
        assert_eq!(tries, 4);
    }
}
