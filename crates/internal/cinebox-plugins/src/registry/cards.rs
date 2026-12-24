//! The cards of plugins the user keeps: marked for the lists, or watched. A removed plugin leaves them.

use std::borrow::Cow;

use super::records::Records;
use super::{Origin, Registry};
use crate::manifest::PluginId;
use crate::section::Card;
use crate::store::StoreError;

/// What the user said about a card.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct CardMark {
    /// Means something only to the app.
    pub status: Option<String>,

    pub is_liked: bool,
}

/// A card in the lists of the user, as it was when its mark last changed.
#[derive(Debug, Clone, PartialEq)]
pub struct ListedCard {
    pub plugin: PluginId,

    pub card: Card,

    pub mark: CardMark,

    /// When the mark last changed, in unix seconds.
    pub updated_at: i64,
}

/// A card in the history, as it was when it was last watched.
#[derive(Debug, Clone, PartialEq)]
pub struct WatchedCard {
    pub plugin: PluginId,

    pub card: Card,

    /// When it was last watched, in unix seconds.
    pub updated_at: i64,
}

impl CardMark {
    pub(crate) fn is_empty(&self) -> bool {
        self.status.is_none() && !self.is_liked
    }
}

impl Registry {
    /// The cards with a mark, the last changed first. Those of removed plugins are there too, without their `play` and
    /// the links of their posters.
    pub async fn listed_cards(&self) -> Result<Vec<ListedCard>, StoreError> {
        let records = self.inner.ledger.snapshot();
        let mut listed = self.inner.store.listed_cards().await?;

        for ListedCard { plugin, card, .. } in &mut listed {
            card.origin = stored_origin(&records, plugin);
        }

        Ok(listed)
    }

    /// Replace the mark of `card`, and the card itself as it was stored before. An empty mark takes it out of the lists.
    ///
    /// # Errors
    ///
    /// [`StoreError::TmdbCard`] for a title of TMDB.
    pub async fn set_card_mark(&self, plugin: &PluginId, card: &Card, mark: &CardMark) -> Result<(), StoreError> {
        let _code = self.inner.code.read().await;

        self.inner.store.set_card_mark(plugin, &self.known_part(plugin, card), mark).await
    }

    /// The history, the last watched first. Cards of plugins that were removed are as in [`Self::listed_cards`].
    pub async fn watched_cards(&self, limit: usize) -> Result<Vec<WatchedCard>, StoreError> {
        let records = self.inner.ledger.snapshot();
        let mut watched = self.inner.store.watched_cards(limit).await?;

        for WatchedCard { plugin, card, .. } in &mut watched {
            card.origin = stored_origin(&records, plugin);
        }

        Ok(watched)
    }

    /// Put `card` on top of the history.
    ///
    /// # Errors
    ///
    /// [`StoreError::TmdbCard`] for a title of TMDB.
    pub async fn note_watched(&self, plugin: &PluginId, card: &Card) -> Result<(), StoreError> {
        let _code = self.inner.code.read().await;

        self.inner.store.note_watched(plugin, &self.known_part(plugin, card)).await
    }

    /// A card may be on the screen longer than the plugin that gave it is installed. Then what a removal has erased in
    /// the database must not come back there.
    ///
    /// Whoever stores the result holds the folder of the code until then, so no removal comes in between.
    fn known_part<'card>(&self, plugin: &PluginId, card: &'card Card) -> Cow<'card, Card> {
        let is_known = self.inner.ledger.get(plugin).is_some_and(|record| record.origin == card.origin);

        if is_known { Cow::Borrowed(card) } else { Cow::Owned(card.outliving()) }
    }
}

/// What a card in the database has from its plugin is of the installation that is there, because one that ends takes it
/// out. The rest is good for any.
///
/// `records` are from before the card was read. If the plugin was erased and installed again since, the card counts as
/// one of the installation that ended, and loses what it has, but never gives it to the wrong one.
fn stored_origin(records: &Records, plugin: &PluginId) -> Origin {
    records.get(plugin).map(|record| record.origin).unwrap_or_default()
}
