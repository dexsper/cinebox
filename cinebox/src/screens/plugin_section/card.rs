//! The cards of a section as tiles.

use cinebox_core::CatalogItem;
use cinebox_plugins::{Card, CardShape, PluginId};

use crate::app::nav::{MediaRef, NavAction};
use crate::screens::tile::Tiled;
use crate::services::Services;
use crate::services::settings_input::tmdb_key_problem;
use crate::title::{PluginCard, PosterRef, TitleCard, TitleRef, told_item};
use crate::widgets::poster::{Caption, Fit, Tile};

/// What a plugin gave for its section.
pub(super) type SectionCard = TitleCard<NamedTitle>;

/// A title of TMDB that a plugin named. TMDB has its details, the plugin may have given nothing but the id.
#[derive(Debug, Clone)]
pub(super) struct NamedTitle {
    plugin: PluginId,

    card: Card,

    /// All there is to say until TMDB has answered.
    told: CatalogItem,
}

impl SectionCard {
    /// `None` for a card that has neither an id of TMDB nor a title, which no plugin can give.
    #[must_use]
    pub(super) fn new(plugin: &PluginId, card: Card) -> Option<Self> {
        let Some(media) = TitleRef::of_card(plugin, &card.id).tmdb() else {
            return PluginCard::new(plugin.clone(), card).map(|card| Self::Plugin(Box::new(card)));
        };

        let told = told_item(media, &card);

        Some(Self::Tmdb(NamedTitle { plugin: plugin.clone(), card, told }))
    }
}

impl NamedTitle {
    fn media(&self) -> MediaRef {
        MediaRef { kind: self.told.kind, id: self.told.id }
    }

    fn own_poster(&self) -> Option<PosterRef<'_>> {
        Some(PosterRef::of_plugin(&self.plugin, self.card.poster.as_ref()?))
    }

    fn known_tile<'a>(&'a self, item: &'a CatalogItem) -> Tile<'a> {
        let of_tmdb = item.poster_path.as_deref().map(PosterRef::Tmdb);
        let own = self.own_poster();

        let is_own = match self.card.shape {
            CardShape::Poster => of_tmdb.is_none(),
            // TMDB has only upright posters, and little would be left of one.
            CardShape::Wide | CardShape::Square => own.is_some(),
        };

        let (poster, fit) = if is_own { (own, Fit::Crop) } else { (of_tmdb, Fit::Stretch) };
        let note = self.card.note.as_deref();
        let caption = note.map_or(Caption::Year(item.year), |note| Caption::Note(Some(note)));

        Tile { title: &item.title, caption, vote: item.vote, poster, fit, is_awaited: false }
    }
}

impl Tiled for NamedTitle {
    fn id(&self) -> TitleRef<'_> {
        TitleRef::from(&self.told)
    }

    fn shape(&self) -> CardShape {
        self.card.shape
    }

    fn name(&self) -> &str {
        &self.told.title
    }

    fn tile<'a>(&'a self, svc: &'a Services) -> Tile<'a> {
        let media = self.media();

        if let Some(item) = svc.tmdb_cards.visible(media) {
            return self.known_tile(item);
        }

        let is_awaited = tmdb_key_problem(&svc.settings).is_none() && svc.tmdb_cards.is_awaited(media);
        // Its number would only flash up before the title.
        let title = if is_awaited && self.card.title.is_none() { "" } else { &self.told.title };
        let caption = Caption::Note(self.card.note.as_deref());

        Tile { title, caption, vote: None, poster: self.own_poster(), fit: Fit::Crop, is_awaited }
    }

    fn open(&self) -> NavAction {
        NavAction::OpenCard { plugin: self.plugin.clone(), card: Box::new(self.card.clone()) }
    }
}

#[cfg(test)]
mod tests {
    use cinebox_core::{MediaKind, TmdbId};
    use cinebox_plugins::{CardId, CardPlay, Origin, Poster, TitleKind};
    use serde_json::json;

    use super::*;
    use crate::ui_tests::support::offline_services;

    const OWN_POSTER: &str = "https://img.test/1.jpg";

    fn plugin() -> PluginId {
        PluginId::parse("test.films").unwrap()
    }

    fn matrix() -> Card {
        Card {
            id: CardId::Tmdb { kind: TitleKind::Movie, id: 603 },
            title: None,
            poster: Poster::parse(OWN_POSTER),
            shape: CardShape::Poster,
            note: None,
            play: None,
            origin: Origin::default(),
        }
    }

    fn of_tmdb() -> CatalogItem {
        CatalogItem {
            id: TmdbId::new(603),
            kind: MediaKind::Movie,
            title: String::from("The Matrix"),
            year: Some(1999),
            vote: Some(8.2),
            poster_path: Some(String::from("/1.jpg")),
        }
    }

    fn section_card(card: Card) -> SectionCard {
        SectionCard::new(&plugin(), card).unwrap()
    }

    fn known_tile(card: Card) -> (Option<String>, String) {
        let SectionCard::Tmdb(card) = section_card(card) else { panic!("it is a title of TMDB") };
        let item = of_tmdb();
        let tile = card.known_tile(&item);
        let Caption::Note(note) = tile.caption else { return (None, format!("{:?}", tile.poster)) };

        (note.map(str::to_owned), format!("{:?}", tile.poster))
    }

    #[test]
    fn a_card_of_the_plugin_opens_as_its_own() {
        let card = Card { id: CardId::Own(String::from("7")), title: Some(String::from("News")), ..matrix() };

        let action = section_card(card.clone()).open();

        assert_eq!(action, NavAction::OpenCard { plugin: plugin(), card: Box::new(card) });
    }

    #[test]
    fn a_title_of_tmdb_opens_as_the_plugin_gave_it() {
        let action = section_card(matrix()).open();

        assert_eq!(action, NavAction::OpenCard { plugin: plugin(), card: Box::new(matrix()) });
    }

    #[test]
    fn a_title_of_tmdb_that_the_plugin_plays_opens_as_its_own() {
        let file = json!({ "id": "1", "title": "Live" });
        let play = CardPlay { source: String::from("hd"), file: serde_json::from_value(file).unwrap() };
        let card = Card { play: Some(play), ..matrix() };

        let action = section_card(card.clone()).open();

        assert_eq!(action, NavAction::OpenCard { plugin: plugin(), card: Box::new(card) });
    }

    #[test]
    fn only_an_upright_card_has_the_poster_of_tmdb() {
        let (_, upright) = known_tile(matrix());
        let (_, wide) = known_tile(Card { shape: CardShape::Wide, ..matrix() });

        assert_eq!(upright, r#"Some(Tmdb("/1.jpg"))"#);
        assert!(wide.contains("Plugin"), "{wide}");
    }

    #[test]
    fn the_note_of_the_plugin_is_shown_for_the_year() {
        let (without, _) = known_tile(matrix());
        let (with, _) = known_tile(Card { note: Some(String::from("S01E05")), ..matrix() });

        assert_eq!(without, None);
        assert_eq!(with.as_deref(), Some("S01E05"));
    }

    #[test]
    fn a_title_without_a_name_is_blank_until_tmdb_has_answered() {
        let mut services = offline_services();
        let card = section_card(matrix());

        let while_awaited = card.tile(&services).title.to_owned();
        services.settings.tmdb.api_key = cinebox_core::SecretString::from("");
        let without_key = card.tile(&services).title.to_owned();

        assert_eq!((while_awaited.as_str(), without_key.as_str()), ("", "TMDB 603"));
    }
}
