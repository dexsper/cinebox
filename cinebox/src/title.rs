//! What names a title and its poster, whether TMDB or a plugin has it.

use std::borrow::Borrow;
use std::fmt;
use std::hash::{Hash, Hasher};

use cinebox_core::{CatalogItem, MediaKind, TmdbId, media_cache_id, tmdb_path_of_link};
use cinebox_plugins::{Card, CardId, CardPlay, CardShape, Origin, PluginId, Poster, TitleKind};

use crate::app::nav::MediaRef;

/// A map by it can be asked with a [`TitleRef`], which takes no allocation to make.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum TitleId {
    Tmdb {
        kind: MediaKind,
        id: TmdbId,
    },

    /// A card that only its plugin knows; `item` is the plugin's own id of it.
    Plugin {
        plugin: PluginId,
        item: String,
    },
}

/// A borrowed [`TitleId`], to look a title up by on every frame.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TitleRef<'a> {
    Tmdb { kind: MediaKind, id: TmdbId },
    Plugin { plugin: &'a PluginId, item: &'a str },
}

/// What a map by [`TitleId`] is asked with. A [`TitleRef`] is no part of a `TitleId`, so the map cannot give one out to
/// compare with; it gives this instead.
pub(crate) trait TitleKey {
    fn as_title_ref(&self) -> TitleRef<'_>;
}

/// Borrowed from the title it belongs to, so that a tile can name its poster on every frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PosterRef<'a> {
    /// A path of TMDB, such as `/abc.jpg`.
    Tmdb(&'a str),

    /// A picture that only `plugin` has.
    Plugin { plugin: &'a PluginId, poster: &'a Poster },
}

/// A card that only its plugin knows, and never a title of TMDB: that one is kept by the app itself, whoever gave it.
#[derive(Clone, PartialEq)]
pub(crate) struct PluginCard {
    pub plugin: PluginId,

    /// The plugin's own id of it.
    pub item: String,

    pub title: String,

    /// As the plugin gave it. [`Self::poster()`] says how to load it.
    pub poster: Option<Poster>,

    pub shape: CardShape,

    pub note: Option<String>,

    pub play: Option<CardPlay>,

    pub origin: Origin,
}

/// A title of either kind, for a place that shows both side by side. `T` is what such a place knows of one of TMDB.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TitleCard<T = CatalogItem> {
    Tmdb(T),

    /// Only its plugin knows it.
    Plugin(Box<PluginCard>),
}

impl TitleKey for TitleId {
    fn as_title_ref(&self) -> TitleRef<'_> {
        match self {
            Self::Tmdb { kind, id } => TitleRef::Tmdb { kind: *kind, id: *id },
            Self::Plugin { plugin, item } => TitleRef::Plugin { plugin, item },
        }
    }
}

impl TitleKey for TitleRef<'_> {
    fn as_title_ref(&self) -> TitleRef<'_> {
        *self
    }
}

impl PartialEq for dyn TitleKey + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.as_title_ref() == other.as_title_ref()
    }
}

impl Eq for dyn TitleKey + '_ {}

impl Hash for dyn TitleKey + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_title_ref().hash(state);
    }
}

// Not derived: a map finds a title only if it and the key that asks for it have the same hash.
impl Hash for TitleId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_title_ref().hash(state);
    }
}

impl<'a> Borrow<dyn TitleKey + 'a> for TitleId {
    fn borrow(&self) -> &(dyn TitleKey + 'a) {
        self
    }
}

impl From<TitleRef<'_>> for TitleId {
    fn from(title: TitleRef<'_>) -> Self {
        match title {
            TitleRef::Tmdb { kind, id } => Self::Tmdb { kind, id },
            TitleRef::Plugin { plugin, item } => Self::Plugin { plugin: plugin.clone(), item: item.to_owned() },
        }
    }
}

impl<'a> TitleRef<'a> {
    /// What a card that `plugin` gave stands for: a title of TMDB if the card names one, whatever else it has.
    #[must_use]
    pub(crate) fn of_card(plugin: &'a PluginId, card: &'a CardId) -> Self {
        match card {
            CardId::Tmdb { kind, id } => Self::Tmdb { kind: media_kind(*kind), id: TmdbId::new(*id) },
            CardId::Own(item) => Self::Plugin { plugin, item },
        }
    }

    /// `None` for a card of a plugin.
    #[must_use]
    pub(crate) fn tmdb(self) -> Option<MediaRef> {
        match self {
            Self::Tmdb { kind, id } => Some(MediaRef { kind, id }),
            Self::Plugin { .. } => None,
        }
    }
}

impl<'a> From<&'a TitleId> for TitleRef<'a> {
    fn from(title: &'a TitleId) -> Self {
        title.as_title_ref()
    }
}

impl From<MediaRef> for TitleRef<'_> {
    fn from(MediaRef { kind, id }: MediaRef) -> Self {
        Self::Tmdb { kind, id }
    }
}

impl From<&CatalogItem> for TitleRef<'_> {
    fn from(item: &CatalogItem) -> Self {
        Self::Tmdb { kind: item.kind, id: item.id }
    }
}

impl<'a> From<&'a PluginCard> for TitleRef<'a> {
    fn from(card: &'a PluginCard) -> Self {
        Self::Plugin { plugin: &card.plugin, item: &card.item }
    }
}

impl<'a> PosterRef<'a> {
    /// The poster of a card of `plugin`. One at TMDB is a poster of TMDB, whoever gave the link: the app has its own
    /// way there and keeps it.
    #[must_use]
    pub(crate) fn of_plugin(plugin: &'a PluginId, poster: &'a Poster) -> Self {
        let of_tmdb = poster.link().and_then(tmdb_path_of_link);

        of_tmdb.map_or(Self::Plugin { plugin, poster }, Self::Tmdb)
    }
}

impl From<CatalogItem> for TitleCard {
    fn from(item: CatalogItem) -> Self {
        Self::Tmdb(item)
    }
}

impl PluginCard {
    /// `None` for a title of TMDB. Every other card has a title, or its plugin could not have given it.
    #[must_use]
    pub(crate) fn new(plugin: PluginId, card: Card) -> Option<Self> {
        let Card { id, title, poster, shape, note, play, origin } = card;
        let CardId::Own(item) = id else { return None };

        Some(Self { plugin, item, title: title?, poster, shape, note, play, origin })
    }

    /// The card as the plugin gave it.
    #[must_use]
    pub(crate) fn to_card(&self) -> Card {
        Card {
            id: CardId::Own(self.item.clone()),
            title: Some(self.title.clone()),
            poster: self.poster.clone(),
            shape: self.shape,
            note: self.note.clone(),
            play: self.play.clone(),
            origin: self.origin,
        }
    }

    #[must_use]
    pub(crate) fn poster(&self) -> Option<PosterRef<'_>> {
        Some(PosterRef::of_plugin(&self.plugin, self.poster.as_ref()?))
    }
}

/// Names a title for good in the database of the plugins: `movie:603`, or `plugin:com.example.tv:news` for a card that
/// only its plugin knows. No kind of TMDB is called `plugin`, and no plugin id has a colon.
#[must_use]
pub(crate) fn card_key<'a>(title: impl Into<TitleRef<'a>>) -> String {
    match title.into() {
        TitleRef::Tmdb { kind, id } => media_cache_id(kind, id),
        TitleRef::Plugin { plugin, item } => format!("plugin:{plugin}:{item}"),
    }
}

/// What the card of a plugin alone tells of the title of TMDB that it names.
#[must_use]
pub(crate) fn told_item(MediaRef { kind, id }: MediaRef, card: &Card) -> CatalogItem {
    let of_file = card.play.as_ref().map(|play| play.file.title.as_str());
    let told = card.title.as_deref().or(of_file);
    let title = told.map_or_else(|| format!("TMDB {}", id.get()), str::to_owned);
    // The app keeps it as the poster of the title, and those are all upright.
    let poster = card.poster.as_ref().filter(|_| card.shape == CardShape::Poster);
    let poster_path = poster.and_then(Poster::link).and_then(tmdb_path_of_link).map(str::to_owned);

    CatalogItem { id, kind, title, year: None, vote: None, poster_path }
}

fn media_kind(kind: TitleKind) -> MediaKind {
    match kind {
        TitleKind::Movie => MediaKind::Movie,
        TitleKind::Tv => MediaKind::Tv,
    }
}

impl fmt::Debug for TitleId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_title_ref().fmt(formatter)
    }
}

impl fmt::Debug for TitleRef<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tmdb { kind, id } => formatter.debug_struct("Tmdb").field("kind", kind).field("id", id).finish(),
            // The id may be an address with a token.
            Self::Plugin { plugin, .. } => {
                formatter.debug_struct("Plugin").field("plugin", plugin).finish_non_exhaustive()
            }
        }
    }
}

impl fmt::Debug for PosterRef<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tmdb(path) => formatter.debug_tuple("Tmdb").field(path).finish(),
            // The link may carry a token.
            Self::Plugin { plugin, .. } => {
                formatter.debug_struct("Plugin").field("plugin", plugin).finish_non_exhaustive()
            }
        }
    }
}

impl fmt::Debug for PluginCard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The title says what the user watches. The id, the link and what is played may carry a token.
        formatter.debug_struct("PluginCard").field("plugin", &self.plugin).finish_non_exhaustive()
    }
}

/// The card `item` of the plugin `test.films`, for tests.
#[cfg(test)]
pub(crate) fn plugin_title(item: &str) -> TitleId {
    let plugin = PluginId::parse("test.films").unwrap();

    TitleId::Plugin { plugin, item: item.to_owned() }
}

/// The card that [`plugin_title`] names, with nothing but a title.
#[cfg(test)]
pub(crate) fn plugin_card(item: &str) -> PluginCard {
    let plugin = PluginId::parse("test.films").unwrap();
    let title = format!("Card {item}");

    PluginCard {
        plugin,
        item: item.to_owned(),
        title,
        poster: None,
        shape: CardShape::Poster,
        note: None,
        play: None,
        origin: Origin::default(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const LINK: &str = "https://img.test/1.jpg?token=secret";

    fn with_poster(url: &str) -> PluginCard {
        PluginCard { poster: Poster::parse(url), ..plugin_card("news") }
    }

    #[test]
    fn a_card_of_a_plugin_has_no_place_in_tmdb() {
        let title = plugin_title("603");

        assert_eq!(title.as_title_ref().tmdb(), None);
    }

    #[test]
    fn a_link_of_a_plugin_stays_out_of_the_logs() {
        let plugin = PluginId::parse("test.films").unwrap();
        let poster = PosterRef::Plugin { plugin: &plugin, poster: &Poster::parse(LINK).unwrap() };

        let logged = format!("{poster:?}");

        assert!(!logged.contains("secret"));
    }

    #[test]
    fn a_card_of_a_plugin_is_logged_without_what_it_is() {
        let card = PluginCard { item: String::from(LINK), ..with_poster(LINK) };

        let logged = format!("{card:?} {:?}", TitleId::from(TitleRef::from(&card)));

        assert_eq!(
            logged,
            r#"PluginCard { plugin: PluginId("test.films"), .. } Plugin { plugin: PluginId("test.films"), .. }"#
        );
    }

    #[test]
    fn a_map_finds_a_title_by_its_borrowed_ids() {
        let film = TitleRef::Tmdb { kind: MediaKind::Movie, id: TmdbId::new(603) };
        let card = plugin_card("603");
        let titles = HashSet::from([TitleId::from(film), TitleId::from(TitleRef::from(&card))]);

        let is_there = |title: TitleRef<'_>| titles.contains(&title as &dyn TitleKey);

        assert!(is_there(film));
        assert!(is_there(TitleRef::from(&card)));
        assert!(!is_there(TitleRef::Tmdb { kind: MediaKind::Tv, id: TmdbId::new(603) }));
        assert!(!is_there(TitleRef::Plugin { plugin: &card.plugin, item: "604" }));
        assert!(!is_there(TitleRef::Plugin { plugin: &PluginId::parse("test.shows").unwrap(), item: "603" }));
    }

    #[test]
    fn a_card_of_a_plugin_is_named_by_the_plugin_and_its_id() {
        let PluginCard { plugin, .. } = plugin_card("603");
        let id = CardId::Own(String::from("603"));

        let title = TitleRef::of_card(&plugin, &id);

        assert_eq!(TitleId::from(title), plugin_title("603"));
        assert_eq!(title, TitleRef::from(&plugin_card("603")));
    }

    #[test]
    fn a_card_with_tmdb_is_the_title_of_tmdb() {
        let PluginCard { plugin, .. } = plugin_card("603");
        let id = CardId::Tmdb { kind: TitleKind::Tv, id: 1_399 };

        let title = TitleRef::of_card(&plugin, &id);

        assert_eq!(title, TitleRef::Tmdb { kind: MediaKind::Tv, id: TmdbId::new(1_399) });
    }

    #[test]
    fn a_title_of_tmdb_is_no_card_of_a_plugin() {
        let film = Card { id: CardId::Tmdb { kind: TitleKind::Movie, id: 603 }, ..plugin_card("603").to_card() };

        assert_eq!(PluginCard::new(plugin_card("603").plugin, film), None);
    }

    #[test]
    fn a_card_goes_back_to_its_plugin_unchanged() {
        let card = Card {
            poster: Poster::parse(LINK),
            shape: CardShape::Wide,
            note: Some(String::from("Live")),
            ..plugin_card("news").to_card()
        };

        let kept = PluginCard::new(plugin_card("news").plugin, card.clone()).unwrap();

        assert_eq!(kept.to_card(), card);
    }

    #[test]
    fn a_poster_at_tmdb_is_loaded_as_one_of_tmdb() {
        for url in ["https://image.tmdb.org/t/p/original/a.jpg", "http://image.tmdb.org/t/p/w185/a.jpg"] {
            assert_eq!(with_poster(url).poster(), Some(PosterRef::Tmdb("/a.jpg")), "{url}");
        }
    }

    #[test]
    fn a_poster_at_tmdb_keeps_nothing_but_its_path() {
        let card = with_poster("https://image.tmdb.org/t/p/w500/a.jpg?token=hunter2#x");

        assert_eq!(card.poster(), Some(PosterRef::Tmdb("/a.jpg")));
    }

    #[test]
    fn a_poster_elsewhere_is_loaded_for_the_plugin() {
        let url = "https://img.test/t/p/w185/a.jpg";
        let PluginCard { plugin, .. } = plugin_card("news");
        let poster = Poster::parse(url).unwrap();

        assert_eq!(with_poster(url).poster(), Some(PosterRef::Plugin { plugin: &plugin, poster: &poster }));
    }

    #[test]
    fn a_card_without_a_picture_has_no_poster() {
        assert_eq!(plugin_card("news").poster(), None);
    }
}
