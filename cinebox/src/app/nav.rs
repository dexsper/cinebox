use cinebox_core::{CatalogItem, CreditPerson, LibraryList, MediaKind, Section, TmdbId};
use cinebox_tmdb::ShelfId;

use crate::screens::discover::DiscoverFilters;
use crate::screens::source_popup::PickedSource;
use crate::widgets::focus::FocusMark;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Home,
    Section { section: Section },
    Category { id: ShelfId },
    Discover { section: Section },
    Library,
    Search,
    Media { kind: MediaKind, id: TmdbId },
    Person { id: TmdbId },
    Torrents { kind: MediaKind, id: TmdbId },
    Source { kind: MediaKind, id: TmdbId },
    Player { kind: MediaKind, id: TmdbId },
}

/// A movie or series a detail screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MediaRef {
    pub(crate) kind: MediaKind,
    pub(crate) id: TmdbId,
}

/// Top-level destination in the side rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RailEntry {
    Home,
    Section(Section),
    Library,
}

impl Screen {
    /// Browse screens get the side rail; detail and playback screens do not.
    #[must_use]
    pub(crate) const fn shows_rail(self) -> bool {
        matches!(
            self,
            Self::Home
                | Self::Section { .. }
                | Self::Category { .. }
                | Self::Discover { .. }
                | Self::Library
                | Self::Search
        )
    }

    #[must_use]
    pub(crate) const fn is_player(self) -> bool {
        matches!(self, Self::Player { .. })
    }

    /// Opened from the side menu itself rather than from another screen.
    #[must_use]
    pub(crate) const fn is_rail_destination(self) -> bool {
        matches!(self, Self::Home | Self::Section { .. } | Self::Library)
    }

    /// Rail entry highlighted while this screen is shown.
    #[must_use]
    pub(crate) const fn rail_entry(self) -> Option<RailEntry> {
        match self {
            Self::Home => Some(RailEntry::Home),
            Self::Section { section } | Self::Discover { section } => Some(RailEntry::Section(section)),
            Self::Category { id } => Some(shelf_rail_entry(id)),
            Self::Library => Some(RailEntry::Library),
            Self::Search
            | Self::Media { .. }
            | Self::Person { .. }
            | Self::Torrents { .. }
            | Self::Source { .. }
            | Self::Player { .. } => None,
        }
    }
}

/// A shelf opened in full stays under the menu entry it came from.
const fn shelf_rail_entry(id: ShelfId) -> RailEntry {
    match id {
        ShelfId::Home(_) => RailEntry::Home,
        ShelfId::Section(section, _) => RailEntry::Section(section),
    }
}

/// Settings page that a "fix it" button on an error or empty state jumps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsPage {
    General,
    Parser,
    TorrServer,
    Tmdb,
    Plugins,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NavAction {
    OpenSettings,
    OpenSettingsAt(SettingsPage),
    OpenOnboarding,
    GoBack,
    OpenRail(RailEntry),
    OpenCategory { id: ShelfId, items: Vec<CatalogItem> },
    OpenDiscover { section: Section, filters: DiscoverFilters },
    OpenLibrary { list: LibraryList },
    OpenSearch { query: String },
    OpenMedia { item: CatalogItem },
    OpenPerson { person: CreditPerson },
    WatchTorrents,
    WatchSource(Box<PickedSource>),
}

#[derive(Debug, Clone)]
pub(crate) struct Nav {
    stack: Vec<Screen>,
    /// Where the focus was on each stacked screen when the next one opened, so
    /// Back on a remote lands where the user left off.
    focus: Vec<FocusMark>,
}

impl Nav {
    pub(crate) fn new() -> Self {
        Self { stack: vec![Screen::Home], focus: vec![FocusMark::default()] }
    }

    pub(crate) fn current(&self) -> Screen {
        self.stack.last().copied().unwrap_or(Screen::Home)
    }

    /// Nothing to go back to.
    pub(crate) fn is_root(&self) -> bool {
        self.stack.len() <= 1
    }

    pub(crate) fn push(&mut self, screen: Screen) {
        if self.current() != screen {
            self.stack.push(screen);
            self.focus.push(FocusMark::default());
        }
    }

    pub(crate) fn pop(&mut self) {
        if self.stack.len() > 1 {
            self.stack.pop();
            self.focus.pop();
        }
    }

    /// Jump to a top-level screen: the stack becomes `[Home, screen]`, so Back returns Home.
    pub(crate) fn switch_top(&mut self, screen: Screen) {
        self.stack.truncate(1);
        self.focus.truncate(1);
        self.push(screen);
    }

    /// Remember where the focus is on the current screen.
    pub(crate) fn mark_focus(&mut self, mark: FocusMark) {
        if let Some(slot) = self.focus.last_mut() {
            *slot = mark;
        }
    }

    /// Focus remembered for the current screen.
    pub(crate) fn focus_mark(&self) -> FocusMark {
        self.focus.last().copied().unwrap_or_default()
    }
}

impl Default for Nav {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_root_and_back_stops_there() {
        let mut nav = Nav::new();

        assert_eq!(nav.current(), Screen::Home);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);

        let movie = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) };

        nav.push(movie);
        assert_eq!(nav.current(), movie);

        nav.push(movie);
        assert_eq!(nav.stack.len(), 2);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);
    }

    #[test]
    fn media_and_person_stack() {
        let mut nav = Nav::new();
        let movie = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) };

        let person = Screen::Person { id: TmdbId::new(7) };
        let other = Screen::Media { kind: MediaKind::Tv, id: TmdbId::new(2) };

        nav.push(movie);
        nav.push(person);
        nav.push(other);
        assert_eq!(nav.current(), other);

        nav.pop();
        assert_eq!(nav.current(), person);

        nav.pop();
        assert_eq!(nav.current(), movie);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);
    }

    #[test]
    fn torrents_stack_on_media() {
        let mut nav = Nav::new();
        let movie = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) };

        let torrents = Screen::Torrents { kind: MediaKind::Movie, id: TmdbId::new(1) };

        nav.push(movie);
        nav.push(torrents);
        assert_eq!(nav.current(), torrents);

        nav.pop();
        assert_eq!(nav.current(), movie);
    }

    #[test]
    fn player_stacks_on_torrents() {
        let mut nav = Nav::new();
        let torrents = Screen::Torrents { kind: MediaKind::Movie, id: TmdbId::new(1) };

        let player = Screen::Player { kind: MediaKind::Movie, id: TmdbId::new(1) };

        nav.push(torrents);
        nav.push(player);
        assert_eq!(nav.current(), player);

        nav.pop();
        assert_eq!(nav.current(), torrents);
    }

    #[test]
    fn back_from_a_source_returns_to_the_title() {
        let mut nav = Nav::new();
        let movie = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) };
        let source = Screen::Source { kind: MediaKind::Movie, id: TmdbId::new(1) };
        nav.push(movie);
        nav.push(source);

        nav.pop();

        assert_eq!(nav.current(), movie);
    }

    #[test]
    fn back_from_the_player_returns_to_the_source() {
        let mut nav = Nav::new();
        let source = Screen::Source { kind: MediaKind::Movie, id: TmdbId::new(1) };
        let player = Screen::Player { kind: MediaKind::Movie, id: TmdbId::new(1) };
        nav.push(source);
        nav.push(player);

        nav.pop();

        assert_eq!(nav.current(), source);
    }

    #[test]
    fn source_shows_no_side_menu() {
        let source = Screen::Source { kind: MediaKind::Movie, id: TmdbId::new(1) };

        assert!(!source.shows_rail());
        assert_eq!(source.rail_entry(), None);
    }

    #[test]
    fn focus_mark_returns_with_its_screen() {
        let mut nav = Nav::new();
        let poster = FocusMark { focused: Some(egui::Id::new("poster")), ..FocusMark::default() };

        nav.mark_focus(poster);
        nav.push(Screen::Library);
        assert_eq!(nav.focus_mark(), FocusMark::default());

        nav.pop();
        assert_eq!(nav.focus_mark(), poster);
        assert!(nav.is_root());
    }

    #[test]
    fn category_stacks_on_home() {
        let mut nav = Nav::new();
        let category = Screen::Category { id: ShelfId::Home(cinebox_core::HomeRowId::NowPlaying) };

        nav.push(category);
        assert_eq!(nav.current(), category);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);
    }

    mod switch_top {
        use super::*;

        #[test]
        fn back_from_switched_section_returns_home() {
            let mut nav = Nav::new();
            nav.switch_top(Screen::Section { section: Section::Movies });

            nav.push(Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) });

            nav.switch_top(Screen::Section { section: Section::Tv });

            nav.pop();
            assert_eq!(nav.current(), Screen::Home);
        }

        #[test]
        fn switching_to_home_leaves_only_root() {
            let mut nav = Nav::new();

            nav.push(Screen::Library);
            nav.switch_top(Screen::Home);

            assert_eq!(nav.stack, vec![Screen::Home]);
        }
    }

    #[test]
    fn search_stacks_on_home_and_does_not_duplicate() {
        let mut nav = Nav::new();

        nav.push(Screen::Search);
        assert_eq!(nav.current(), Screen::Search);
        assert_eq!(nav.stack.len(), 2);

        nav.push(Screen::Search);
        assert_eq!(nav.stack.len(), 2);

        nav.pop();
        assert_eq!(nav.current(), Screen::Home);
    }
}
