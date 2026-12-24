//! In-memory mirror of the user's lists. The UI reads it every frame; the databases are written behind it.

use std::collections::{BTreeSet, HashMap};

use cinebox_core::{LibraryEntry, LibraryList, LibraryMark, ListStatus, Section, unix_now};
use cinebox_plugins::PluginId;

use crate::screens::play::WatchCard;
use crate::title::{PluginCard, TitleId, TitleKey, TitleRef};

/// A title with a mark.
#[derive(Debug)]
struct Listed {
    card: WatchCard,

    mark: LibraryMark,

    /// When the mark last changed, in unix seconds.
    updated_at: i64,
}

/// A card of a plugin with a mark.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CardEntry {
    pub card: PluginCard,

    pub mark: LibraryMark,

    /// When the mark last changed, in unix seconds.
    pub updated_at: i64,
}

/// Which titles of a list are shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ListFilter {
    /// Titles of TMDB only.
    Section(Section),

    /// The cards of one plugin.
    Plugin(PluginId),
}

#[derive(Debug, Clone, Copy)]
enum MarkChange {
    Status(Option<ListStatus>),
    Liked(bool),

    /// To [`ListStatus::Watching`], unless the user chose a status.
    Started,
}

#[derive(Debug)]
struct Slot {
    /// Higher is more recently changed.
    seq: u64,
    title: Listed,
}

/// What a screen has made from the library. The screen asks for it on every frame, and it is made anew only when the
/// library has changed.
#[derive(Debug, Default)]
pub(crate) struct LibraryView<T> {
    made_at: Option<u64>,
    value: T,
}

/// Whether the marks of plugin cards have come from the disk.
#[derive(Debug)]
enum CardMarks {
    /// Not yet. The changes made until then, the oldest first, go on top of them.
    Awaited(Vec<(PluginCard, MarkChange)>),

    Known,
}

#[derive(Debug, Default)]
pub(crate) struct Library {
    slots: HashMap<TitleId, Slot>,

    /// How many changes there were.
    revision: u64,

    /// The time of the last change, in unix seconds.
    changed_at: i64,

    card_marks: CardMarks,
}

impl Listed {
    fn passes(&self, filter: &ListFilter) -> bool {
        match filter {
            ListFilter::Section(section) => self.section() == Some(*section),
            ListFilter::Plugin(plugin) => self.plugin() == Some(plugin),
        }
    }

    /// `None` for a card of a plugin, which belongs to no section of the app.
    fn section(&self) -> Option<Section> {
        match &self.card {
            WatchCard::Tmdb { section, .. } => Some(*section),
            WatchCard::Plugin(_) => None,
        }
    }

    fn plugin(&self) -> Option<&PluginId> {
        match &self.card {
            WatchCard::Tmdb { .. } => None,
            WatchCard::Plugin(card) => Some(&card.plugin),
        }
    }
}

impl From<LibraryEntry> for Listed {
    fn from(entry: LibraryEntry) -> Self {
        let LibraryEntry { item, section, mark, updated_at } = entry;

        Self { card: WatchCard::Tmdb { item, section }, mark, updated_at }
    }
}

impl From<CardEntry> for Listed {
    fn from(entry: CardEntry) -> Self {
        let CardEntry { card, mark, updated_at } = entry;

        Self { card: WatchCard::Plugin(Box::new(card)), mark, updated_at }
    }
}

impl MarkChange {
    /// `None` when it changes nothing.
    fn apply(self, mark: LibraryMark) -> Option<LibraryMark> {
        match self {
            Self::Status(status) => Some(LibraryMark { status, ..mark }),
            Self::Liked(liked) => Some(LibraryMark { liked, ..mark }),
            Self::Started if mark.status.is_some() => None,
            Self::Started => Some(LibraryMark { status: Some(ListStatus::Watching), ..mark }),
        }
    }
}

impl Slot {
    fn is_in(&self, list: LibraryList, filter: Option<&ListFilter>) -> bool {
        self.title.mark.in_list(list) && filter.is_none_or(|filter| self.title.passes(filter))
    }

    /// Greater for what was changed later. Titles from two databases have only their times to compare.
    fn age_order(&self) -> (i64, u64) {
        (self.title.updated_at, self.seq)
    }
}

impl<T> LibraryView<T> {
    /// `make` may go by nothing but the library and what [`Self::forget`] is called for.
    pub(crate) fn get(&mut self, library: &Library, make: impl FnOnce(&Library) -> T) -> &T {
        if self.made_at != Some(library.revision) {
            self.value = make(library);
            self.made_at = Some(library.revision);
        }

        &self.value
    }

    /// The user wants to see something else of the library now.
    pub(crate) fn forget(&mut self) {
        self.made_at = None;
    }
}

impl Default for CardMarks {
    fn default() -> Self {
        Self::Awaited(Vec::new())
    }
}

impl Library {
    /// `entries` must be newest first, as [`cinebox_core::Store::library_entries`] returns them.
    pub(crate) fn from_entries(entries: Vec<LibraryEntry>) -> Self {
        let mut library = Self::default();
        library.slots.reserve(entries.len());

        for entry in entries.into_iter().rev() {
            library.put(Listed::from(entry));
        }

        library
    }

    /// Takes in the marks of plugin cards that the disk has, the last changed first. This happens once, and the changes
    /// made until then stay in force. Ends with the cards whose marks are therefore not those of the disk any more.
    pub(crate) fn add_cards(&mut self, stored: Vec<CardEntry>) -> Vec<PluginCard> {
        let changes = match std::mem::replace(&mut self.card_marks, CardMarks::Known) {
            CardMarks::Awaited(changes) => changes,
            CardMarks::Known => Vec::new(),
        };

        // They were made without knowing the rest of the mark.
        for (card, _) in &changes {
            self.forget(TitleRef::from(card));
        }

        for entry in stored.into_iter().rev() {
            self.put(Listed::from(entry));
        }

        let mut unsaved = Vec::new();

        for (card, change) in changes {
            let Some(mark) = change.apply(self.mark(&card)) else { continue };

            let updated_at = self.now();
            self.set(Listed::from(CardEntry { card: card.clone(), mark, updated_at }));
            unsaved.push(card);
        }

        unsaved
    }

    pub(crate) fn mark<'a>(&self, title: impl Into<TitleRef<'a>>) -> LibraryMark {
        self.listed(title.into()).map_or_else(LibraryMark::default, |listed| listed.mark)
    }

    /// The title as it was marked. `None` for one without a mark.
    pub(crate) fn card<'a>(&self, title: impl Into<TitleRef<'a>>) -> Option<&WatchCard> {
        self.listed(title.into()).map(|listed| &listed.card)
    }

    fn listed(&self, title: TitleRef<'_>) -> Option<&Listed> {
        self.slots.get(&title as &dyn TitleKey).map(|slot| &slot.title)
    }

    /// The mark to put on the disk. `None` before [`Self::add_cards`]: a part of the mark may be only there.
    pub(crate) fn settled_mark(&self, card: &PluginCard) -> Option<LibraryMark> {
        match self.card_marks {
            CardMarks::Awaited(_) => None,
            CardMarks::Known => Some(self.mark(card)),
        }
    }

    /// Whether plugin cards were changed before [`Self::add_cards`]. None of that is on the disk.
    pub(crate) fn has_unsettled_changes(&self) -> bool {
        match &self.card_marks {
            CardMarks::Awaited(changes) => !changes.is_empty(),
            CardMarks::Known => false,
        }
    }

    /// The titles in `list`, optionally only some of them, most recently changed first. This sorts them, so a screen
    /// keeps the outcome in a [`LibraryView`].
    pub(crate) fn list(&self, list: LibraryList, filter: Option<&ListFilter>) -> Vec<&WatchCard> {
        let mut slots: Vec<&Slot> = self.slots.values().filter(|slot| slot.is_in(list, filter)).collect();

        slots.sort_unstable_by_key(|slot| std::cmp::Reverse(slot.age_order()));
        slots.into_iter().map(|slot| &slot.title.card).collect()
    }

    pub(crate) fn count(&self, list: LibraryList, filter: Option<&ListFilter>) -> usize {
        self.slots.values().filter(|slot| slot.is_in(list, filter)).count()
    }

    /// The plugins with cards in any list, in the order of their ids.
    pub(crate) fn plugins(&self) -> Vec<PluginId> {
        let plugins: BTreeSet<_> = self.slots.values().filter_map(|slot| slot.title.plugin()).collect();

        plugins.into_iter().cloned().collect()
    }

    pub(crate) fn set_status(&mut self, card: &WatchCard, status: Option<ListStatus>) {
        self.change(card, MarkChange::Status(status));
    }

    pub(crate) fn set_liked(&mut self, card: &WatchCard, liked: bool) {
        self.change(card, MarkChange::Liked(liked));
    }

    /// Returns `true` when the status was empty and is now [`ListStatus::Watching`].
    pub(crate) fn mark_watching_if_unset(&mut self, card: &WatchCard) -> bool {
        self.change(card, MarkChange::Started)
    }

    /// `false` when there was nothing to change.
    fn change(&mut self, card: &WatchCard, change: MarkChange) -> bool {
        let Some(mark) = change.apply(self.mark(card.id())) else { return false };

        let updated_at = self.now();
        self.set(Listed { card: card.clone(), mark, updated_at });

        if let (WatchCard::Plugin(card), CardMarks::Awaited(changes)) = (card, &mut self.card_marks) {
            changes.push((card.as_ref().clone(), change));
        }

        true
    }

    fn set(&mut self, title: Listed) {
        if title.mark.is_empty() {
            self.forget(title.card.id());
            return;
        }

        self.put(title);
    }

    fn put(&mut self, title: Listed) {
        self.revision += 1;
        self.changed_at = self.changed_at.max(title.updated_at);

        let id = TitleId::from(title.card.id());
        self.slots.insert(id, Slot { seq: self.revision, title });
    }

    fn forget(&mut self, title: TitleRef<'_>) {
        if self.slots.remove(&title as &dyn TitleKey).is_some() {
            self.revision += 1;
        }
    }

    // Never before the last change, or a clock that was set back would put a new change below the old ones.
    fn now(&self) -> i64 {
        unix_now().max(self.changed_at)
    }
}

#[cfg(test)]
mod tests {
    use cinebox_core::{CatalogItem, MediaKind, TmdbId};

    use super::*;
    use crate::title::{plugin_card, plugin_title};

    fn movie_item(id: u32) -> CatalogItem {
        CatalogItem {
            id: TmdbId::new(id),
            kind: MediaKind::Movie,
            title: format!("Movie {id}"),
            year: None,
            vote: None,
            poster_path: None,
        }
    }

    fn movie(id: u32) -> WatchCard {
        WatchCard::Tmdb { item: movie_item(id), section: Section::Movies }
    }

    fn card(item: &str) -> WatchCard {
        WatchCard::Plugin(Box::new(plugin_card(item)))
    }

    fn ids(cards: &[&WatchCard]) -> Vec<u32> {
        let ids = cards.iter().map(|card| match card {
            WatchCard::Tmdb { item, .. } => item.id.get(),
            WatchCard::Plugin(card) => panic!("{card:?} is not a title of TMDB"),
        });

        ids.collect()
    }

    fn names<'card>(cards: &[&'card WatchCard]) -> Vec<&'card str> {
        cards.iter().map(|card| card.title()).collect()
    }

    #[test]
    fn list_is_most_recently_changed_first() {
        let mut library = Library::default();
        let planned = LibraryList::Status(ListStatus::Planned);

        library.set_status(&movie(1), Some(ListStatus::Planned));
        library.set_status(&movie(2), Some(ListStatus::Planned));
        library.set_status(&movie(1), Some(ListStatus::Planned));

        assert_eq!(ids(&library.list(planned, None)), vec![1, 2]);
    }

    #[test]
    fn loaded_entries_keep_database_order() {
        let entry = |id| LibraryEntry {
            item: movie_item(id),
            section: Section::Movies,
            mark: LibraryMark { status: None, liked: true },
            updated_at: 0,
        };
        let library = Library::from_entries(vec![entry(5), entry(3)]);

        assert_eq!(ids(&library.list(LibraryList::Liked, None)), vec![5, 3]);
    }

    #[test]
    fn clearing_everything_forgets_the_title() {
        let mut library = Library::default();

        library.set_liked(&movie(1), true);
        library.set_liked(&movie(1), false);

        assert_eq!(library.count(LibraryList::Liked, None), 0);
    }

    #[test]
    fn mark_watching_keeps_existing_status() {
        let mut library = Library::default();
        library.set_status(&movie(1), Some(ListStatus::Dropped));

        let changed = library.mark_watching_if_unset(&movie(1));

        assert!(!changed);
    }

    #[test]
    fn section_filter_hides_other_sections() {
        let mut library = Library::default();
        let watching = LibraryList::Status(ListStatus::Watching);
        let cartoon = WatchCard::Tmdb { item: movie_item(2), section: Section::Cartoons };
        library.set_status(&movie(1), Some(ListStatus::Watching));
        library.set_status(&cartoon, Some(ListStatus::Watching));

        assert_eq!(ids(&library.list(watching, Some(&ListFilter::Section(Section::Cartoons)))), vec![2]);
    }

    #[test]
    fn a_title_and_a_card_with_the_same_id_have_their_own_marks() {
        let mut library = Library::default();
        library.set_status(&movie(603), Some(ListStatus::Planned));
        library.set_status(&card("603"), Some(ListStatus::Dropped));

        let film = library.mark(&TitleId::Tmdb { kind: MediaKind::Movie, id: TmdbId::new(603) });
        let card = library.mark(&plugin_title("603"));

        assert_eq!(film.status, Some(ListStatus::Planned));
        assert_eq!(card.status, Some(ListStatus::Dropped));
    }

    #[test]
    fn an_unknown_card_of_a_plugin_has_no_marks() {
        let mut library = Library::default();
        library.set_liked(&card("ch-101"), true);

        let mark = library.mark(&plugin_title("ch-102"));

        assert_eq!(mark, LibraryMark::default());
    }

    /// The mark that puts a title in `list` and in no other.
    fn mark_of(list: LibraryList) -> LibraryMark {
        match list {
            LibraryList::Status(status) => LibraryMark { status: Some(status), liked: false },
            LibraryList::Liked => LibraryMark { status: None, liked: true },
        }
    }

    #[test]
    fn titles_and_cards_stand_in_every_list_in_the_order_of_their_dates() {
        for list in LibraryList::ALL {
            let mark = mark_of(list);
            let film = |id, updated_at| LibraryEntry { item: movie_item(id), section: Section::Tv, mark, updated_at };
            let card = |item, updated_at| CardEntry { card: plugin_card(item), mark, updated_at };
            let mut library = Library::from_entries(vec![film(1, 40), film(2, 20)]);
            library.add_cards(vec![card("a", 50), card("b", 30), card("c", 10)]);

            assert_eq!(names(&library.list(list, None)), ["Card a", "Movie 1", "Card b", "Movie 2", "Card c"]);

            for other in LibraryList::ALL {
                let expected = if other == list { 5 } else { 0 };
                assert_eq!(library.count(other, None), expected, "{other:?} of titles in {list:?}");
            }
        }
    }

    #[test]
    fn a_change_moves_a_card_above_the_titles() {
        let mut library = Library::default();
        library.add_cards(vec![stored("ch-101", None, true)]);
        library.set_liked(&movie(1), true);

        library.set_status(&card("ch-101"), Some(ListStatus::Planned));

        assert_eq!(names(&library.list(LibraryList::Liked, None)), ["Card ch-101", "Movie 1"]);
    }

    #[test]
    fn a_section_has_no_cards_of_plugins() {
        let mut library = Library::default();
        library.set_liked(&movie(1), true);
        library.set_liked(&card("ch-101"), true);
        let movies = ListFilter::Section(Section::Movies);

        assert_eq!(ids(&library.list(LibraryList::Liked, Some(&movies))), vec![1]);
        assert_eq!(library.count(LibraryList::Liked, Some(&movies)), 1);
    }

    #[test]
    fn a_filter_by_plugin_lets_only_its_cards_through() {
        let other = PluginId::parse("test.shows").unwrap();
        let of_other = Box::new(PluginCard { plugin: other.clone(), ..plugin_card("ch-101") });
        let mut library = Library::default();
        library.set_liked(&movie(1), true);
        library.set_liked(&card("ch-101"), true);
        library.set_liked(&WatchCard::Plugin(of_other.clone()), true);

        let only = ListFilter::Plugin(other);

        assert_eq!(library.list(LibraryList::Liked, Some(&only)), [&WatchCard::Plugin(of_other)]);
        assert_eq!(library.count(LibraryList::Liked, Some(&only)), 1);
    }

    #[test]
    fn a_plugin_is_known_once_and_as_long_as_it_has_cards() {
        let mut library = Library::default();
        library.set_liked(&movie(1), true);
        library.set_liked(&card("ch-101"), true);
        library.set_status(&card("ch-102"), Some(ListStatus::Dropped));
        assert_eq!(library.plugins(), [plugin_card("ch-101").plugin]);

        library.set_liked(&card("ch-101"), false);
        library.set_status(&card("ch-102"), None);

        assert_eq!(library.plugins(), []);
    }

    #[test]
    fn a_view_is_made_anew_only_after_a_change() {
        let mut library = Library::default();
        library.set_liked(&movie(1), true);
        let mut view = LibraryView::<usize>::default();
        let mut made = 0;
        let mut count = |current: &Library| {
            let liked = view.get(current, |changed| {
                made += 1;
                changed.count(LibraryList::Liked, None)
            });

            (*liked, made)
        };

        assert_eq!(count(&library), (1, 1));
        assert_eq!(count(&library), (1, 1), "nothing has changed");
        library.set_liked(&movie(2), true);
        assert_eq!(count(&library), (2, 2), "a new title");
        library.set_liked(&movie(1), false);
        assert_eq!(count(&library), (1, 3), "one title less");
        library.set_liked(&movie(1), false);
        assert_eq!(count(&library), (1, 3), "it was not there any more");
    }

    #[test]
    fn a_view_that_was_forgotten_is_made_anew() {
        let library = Library::default();
        let mut view = LibraryView::<u32>::default();
        view.get(&library, |_| 1);

        view.forget();

        assert_eq!(*view.get(&library, |_| 2), 2);
    }

    fn stored(item: &str, status: Option<ListStatus>, liked: bool) -> CardEntry {
        CardEntry { card: plugin_card(item), mark: LibraryMark { status, liked }, updated_at: 10 }
    }

    #[test]
    fn stored_marks_of_cards_are_known_after_loading() {
        let mut library = Library::default();

        let unsaved = library.add_cards(vec![stored("ch-101", Some(ListStatus::Planned), true)]);

        assert_eq!(unsaved, Vec::new());
        let mark = library.mark(&plugin_card("ch-101"));
        assert_eq!(mark, LibraryMark { status: Some(ListStatus::Planned), liked: true });
    }

    #[test]
    fn a_change_during_loading_goes_on_top_of_the_stored_mark() {
        let mut library = Library::default();
        library.set_liked(&card("ch-101"), true);

        let unsaved = library.add_cards(vec![stored("ch-101", Some(ListStatus::Planned), false)]);

        assert_eq!(unsaved, vec![plugin_card("ch-101")]);
        let mark = library.settled_mark(&plugin_card("ch-101"));
        assert_eq!(mark, Some(LibraryMark { status: Some(ListStatus::Planned), liked: true }));
    }

    #[test]
    fn a_mark_taken_off_during_loading_does_not_come_back() {
        let mut library = Library::default();
        library.set_status(&card("ch-101"), Some(ListStatus::Dropped));
        library.set_status(&card("ch-101"), None);

        library.add_cards(vec![stored("ch-101", Some(ListStatus::Planned), false)]);

        assert_eq!(library.settled_mark(&plugin_card("ch-101")), Some(LibraryMark::default()));
    }

    #[test]
    fn playback_during_loading_keeps_the_stored_status() {
        let mut library = Library::default();
        library.mark_watching_if_unset(&card("ch-101"));

        let unsaved = library.add_cards(vec![stored("ch-101", Some(ListStatus::Dropped), false)]);

        assert_eq!(unsaved, Vec::new());
        assert_eq!(library.mark(&plugin_card("ch-101")).status, Some(ListStatus::Dropped));
    }

    #[test]
    fn no_mark_of_a_card_is_settled_before_loading_ends() {
        let mut library = Library::default();
        library.set_liked(&card("ch-101"), true);

        let settled = library.settled_mark(&plugin_card("ch-101"));

        assert_eq!(settled, None);
        assert!(library.mark(&plugin_card("ch-101")).liked, "the user sees the change at once");
    }

    #[test]
    fn a_new_change_comes_first_after_the_clock_was_set_back() {
        let from_the_future = LibraryEntry {
            item: movie_item(1),
            section: Section::Movies,
            mark: LibraryMark { status: None, liked: true },
            updated_at: i64::MAX,
        };
        let mut library = Library::from_entries(vec![from_the_future]);

        library.set_liked(&movie(2), true);

        assert_eq!(ids(&library.list(LibraryList::Liked, None)), vec![2, 1]);
    }
}
