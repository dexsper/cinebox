//! Opening a card that a plugin gave.

use cinebox_core::{CatalogItem, Section};
use cinebox_plugins::{Card, PluginId, SourceId};
use egui::Context;
use tracing::error;

use super::App;
use crate::app::nav::{MediaRef, Screen};
use crate::screens::play::{PlayOrigin, PlayRequest, PlaySource, PluginPlay, WatchCard};
use crate::title::{PluginCard, TitleRef, told_item};

impl App {
    /// Plays the card at once if it can be played, and otherwise opens its page: ours for a title of TMDB.
    pub(super) fn open_card(&mut self, plugin: PluginId, card: Card, ctx: &Context) {
        if let Some(request) = self.request_of(&plugin, &card) {
            self.play(request, ctx);
            return;
        }

        if let Some(media) = TitleRef::of_card(&plugin, &card.id).tmdb() {
            let (item, _) = self.known_title(media, &card);
            self.open_media(item);
            return;
        }

        let Some(card) = PluginCard::new(plugin, card) else {
            error!("a card without a title cannot be opened");
            return;
        };

        self.plugin_page.seed(&card);
        let page = self.pages.number_card(card);
        self.nav.push(Screen::PluginPage { page });
    }

    /// `None` for a card that plays nothing by itself, or not any more.
    fn request_of(&self, plugin: &PluginId, card: &Card) -> Option<PlayRequest> {
        let play = self.services.plugins.playable(plugin, card.origin, card.play.as_ref())?;

        let watched = match TitleRef::of_card(plugin, &card.id).tmdb() {
            Some(media) => {
                let (item, section) = self.known_title(media, card);
                WatchCard::Tmdb { item, section }
            }
            None => WatchCard::Plugin(Box::new(PluginCard::new(plugin.clone(), card.clone())?)),
        };

        let source = SourceId { plugin: plugin.clone(), source: play.source.clone() };
        let file = play.file.clone();
        let title = file.title.clone();
        let played = PluginPlay::of_card(watched.id(), source, file);

        Some(PlayRequest {
            card: watched,
            title,
            backdrop_path: None,
            source: PlaySource::Plugin(Box::new(played)),
            origin: PlayOrigin::Card,
        })
    }

    /// The best that is known now, without waiting for the disk or for TMDB.
    fn known_title(&self, media: MediaRef, card: &Card) -> (CatalogItem, Section) {
        if let Some(WatchCard::Tmdb { item, section }) = self.services.library.card(media) {
            return (item.clone(), *section);
        }

        let loaded = self.services.tmdb_cards.known(media).cloned();
        let item = loaded.unwrap_or_else(|| told_item(media, card));

        (item, Section::fallback(media.kind))
    }
}
