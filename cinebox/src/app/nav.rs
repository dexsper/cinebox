use cinebox_core::{CatalogItem, CreditPerson, LibraryList, MediaKind, Section, TmdbId};
use cinebox_plugins::{Card, PluginId};
use cinebox_tmdb::ShelfId;

use super::pages::PageId;
use crate::screens::discover::{DiscoverEntry, DiscoverFilters};
use crate::screens::source_popup::PickedSource;
use crate::title::TitleCard;
use crate::widgets::focus::FocusMark;

/// Every page of the app. The `page` of a card that only its plugin knows is a number of [`super::pages::Pages`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Screen {
    Home,
    Section { section: Section },
    PluginSection { page: PageId },
    Category { id: ShelfId },
    Discover { section: Section },
    Library,
    Search,
    Media { kind: MediaKind, id: TmdbId },
    Person { id: TmdbId },
    Torrents { kind: MediaKind, id: TmdbId },
    Source { kind: MediaKind, id: TmdbId },
    Player { kind: MediaKind, id: TmdbId },
    PluginPage { page: PageId },
    PluginSource { page: PageId },
    PluginPlayer { page: PageId },
}

/// A movie or series a detail screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MediaRef {
    pub(crate) kind: MediaKind,
    pub(crate) id: TmdbId,
}

/// Top-level destination in the side rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum RailEntry {
    Home,
    Section(Section),
    Library,
    /// A section of a plugin.
    Plugin(PageId),
}

impl Screen {
    /// Lists titles to choose from; the pages of one title or person and the player do not.
    #[must_use]
    pub(crate) const fn is_browse(self) -> bool {
        matches!(
            self,
            Self::Home
                | Self::Section { .. }
                | Self::PluginSection { .. }
                | Self::Category { .. }
                | Self::Discover { .. }
                | Self::Library
                | Self::Search
        )
    }

    #[must_use]
    pub(crate) const fn is_player(self) -> bool {
        matches!(self, Self::Player { .. } | Self::PluginPlayer { .. })
    }

    /// The user may be waiting for a plugin here.
    #[must_use]
    pub(crate) const fn asks_plugins(self) -> bool {
        match self {
            Self::PluginSection { .. }
            | Self::Media { .. }
            | Self::Source { .. }
            | Self::PluginPage { .. }
            | Self::PluginSource { .. } => true,
            Self::Home
            | Self::Section { .. }
            | Self::Category { .. }
            | Self::Discover { .. }
            | Self::Library
            | Self::Search
            | Self::Person { .. }
            | Self::Torrents { .. }
            | Self::Player { .. }
            | Self::PluginPlayer { .. } => false,
        }
    }

    /// Opened from the side menu itself rather than from another screen.
    #[must_use]
    pub(crate) const fn is_rail_destination(self) -> bool {
        matches!(self, Self::Home | Self::Section { .. } | Self::PluginSection { .. } | Self::Library)
    }

    /// Rail entry highlighted while this screen is shown.
    #[must_use]
    pub(crate) const fn rail_entry(self) -> Option<RailEntry> {
        match self {
            Self::Home => Some(RailEntry::Home),
            Self::Section { section } | Self::Discover { section } => Some(RailEntry::Section(section)),
            Self::PluginSection { page } => Some(RailEntry::Plugin(page)),
            Self::Category { id } => Some(shelf_rail_entry(id)),
            Self::Library => Some(RailEntry::Library),
            Self::Search
            | Self::Media { .. }
            | Self::Person { .. }
            | Self::Torrents { .. }
            | Self::Source { .. }
            | Self::Player { .. }
            | Self::PluginPage { .. }
            | Self::PluginSource { .. }
            | Self::PluginPlayer { .. } => None,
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
    /// To the screen that the last Back left.
    GoForward,
    OpenRail(RailEntry),
    OpenCategory {
        id: ShelfId,
        items: Vec<TitleCard>,
    },
    OpenDiscover {
        section: Section,
        filters: DiscoverFilters,
        entry: DiscoverEntry,
    },
    OpenLibrary {
        list: LibraryList,
    },
    OpenSearch {
        query: String,
    },
    OpenMedia {
        item: CatalogItem,
    },
    /// What a plugin gave: a card that only the plugin knows, or a title of TMDB that the plugin plays itself.
    OpenCard {
        plugin: PluginId,
        card: Box<Card>,
    },
    OpenPerson {
        person: CreditPerson,
    },
    WatchTorrents,
    WatchSource(Box<PickedSource>),
}

/// A screen in the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Visit {
    screen: Screen,

    /// Where the focus was on the screen when it was left, so that whoever returns goes on from there.
    focus: FocusMark,
}

#[derive(Debug, Clone)]
pub(crate) struct Nav {
    /// Home, then what was opened over it. The last one is on screen.
    stack: Vec<Visit>,

    /// What Back has left since the last new screen, the one that Forward returns to last.
    ahead: Vec<Visit>,
}

impl Visit {
    fn new(screen: Screen) -> Self {
        Self { screen, focus: FocusMark::default() }
    }
}

impl Nav {
    pub(crate) fn new() -> Self {
        Self { stack: vec![Visit::new(Screen::Home)], ahead: Vec::new() }
    }

    pub(crate) fn current(&self) -> Screen {
        self.stack.last().map_or(Screen::Home, |visit| visit.screen)
    }

    /// The entry of the side menu that led to the current screen, which may have none of its own.
    #[must_use]
    pub(crate) fn rail_origin(&self) -> RailEntry {
        let entry = self.stack.iter().rev().find_map(|visit| visit.screen.rail_entry());

        entry.unwrap_or(RailEntry::Home)
    }

    /// Nothing to go back to.
    pub(crate) fn is_root(&self) -> bool {
        self.stack.len() <= 1
    }

    /// Opens `screen`. Whatever Forward could return to is forgotten, also when the screen is open already and only
    /// shows something else from now on.
    pub(crate) fn push(&mut self, screen: Screen) {
        self.ahead.clear();

        if self.current() != screen {
            self.stack.push(Visit::new(screen));
        }
    }

    /// Goes back. Forward never returns to the player, which has stopped by then.
    pub(crate) fn pop(&mut self) {
        if self.is_root() {
            return;
        }

        let left = self.stack.pop().filter(|visit| !visit.screen.is_player());
        self.ahead.extend(left);
    }

    /// Returns to the screen that Back has left last, if any.
    pub(crate) fn forward(&mut self) {
        let next = self.ahead.pop();

        self.stack.extend(next);
    }

    /// Jump to a top-level screen: the stack becomes `[Home, screen]`, so Back returns Home.
    pub(crate) fn switch_top(&mut self, screen: Screen) {
        self.stack.truncate(1);
        self.push(screen);
    }

    /// Takes the screens out that `is_lost` tells, wherever they are, and returns them. Home always stays.
    pub(crate) fn drop_lost(&mut self, is_lost: impl Fn(Screen) -> bool) -> Vec<Screen> {
        let mut lost = Vec::new();
        let behind = std::mem::take(&mut self.stack);

        for (index, visit) in behind.into_iter().enumerate() {
            if index > 0 && is_lost(visit.screen) {
                lost.push(visit.screen);
                continue;
            }

            let before = self.stack.last().map(|kept| kept.screen);
            // Only a lost screen was between the two, and Back would lead from the page to the same page.
            if before == Some(visit.screen) {
                self.mark_focus(visit.focus);
                continue;
            }

            self.stack.push(visit);
        }

        lost.extend(self.drop_lost_ahead(is_lost));

        lost
    }

    /// The same for what Forward returns to.
    fn drop_lost_ahead(&mut self, is_lost: impl Fn(Screen) -> bool) -> Vec<Screen> {
        let mut lost = Vec::new();
        let mut kept: Vec<Visit> = Vec::with_capacity(self.ahead.len());
        let mut before = self.current();

        for visit in self.ahead.drain(..).rev() {
            if is_lost(visit.screen) {
                lost.push(visit.screen);
                continue;
            }

            if visit.screen != before {
                kept.push(visit);
                before = visit.screen;
            }
        }

        kept.reverse();
        self.ahead = kept;

        lost
    }

    /// Wherever the focus was on `from`, it will be on `to`.
    pub(crate) fn move_focus(&mut self, from: egui::Id, to: egui::Id) {
        for visit in self.stack.iter_mut().chain(&mut self.ahead) {
            if visit.focus.focused == Some(from) {
                visit.focus.focused = Some(to);
            }
        }
    }

    /// Remember where the focus is on the current screen.
    pub(crate) fn mark_focus(&mut self, mark: FocusMark) {
        if let Some(visit) = self.stack.last_mut() {
            visit.focus = mark;
        }
    }

    /// Focus remembered for the current screen.
    pub(crate) fn focus_mark(&self) -> FocusMark {
        self.stack.last().map(|visit| visit.focus).unwrap_or_default()
    }

    #[cfg(test)]
    fn screens(&self) -> Vec<Screen> {
        self.stack.iter().map(|visit| visit.screen).collect()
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
    fn a_source_is_no_place_of_the_side_menu() {
        let source = Screen::Source { kind: MediaKind::Movie, id: TmdbId::new(1) };

        assert!(!source.is_browse());
        assert_eq!(source.rail_entry(), None);
    }

    #[test]
    fn a_title_is_entered_from_the_menu_where_it_was_found() {
        let mut nav = Nav::new();
        nav.switch_top(Screen::Section { section: Section::Tv });
        nav.push(Screen::Search);
        nav.push(Screen::Media { kind: MediaKind::Tv, id: TmdbId::new(1) });

        assert_eq!(nav.rail_origin(), RailEntry::Section(Section::Tv));
    }

    #[test]
    fn a_plugin_section_belongs_to_the_side_menu() {
        let page = PageId::new(7);
        let section = Screen::PluginSection { page };

        assert!(section.is_browse());
        assert!(section.is_rail_destination());
        assert_eq!(section.rail_entry(), Some(RailEntry::Plugin(page)));
    }

    #[test]
    fn a_plugin_is_not_updated_while_its_section_may_be_loading() {
        assert!(Screen::PluginSection { page: PageId::new(7) }.asks_plugins());
    }

    #[test]
    fn the_pages_of_a_card_are_no_place_of_the_side_menu() {
        let page = PageId::new(7);

        for screen in [Screen::PluginPage { page }, Screen::PluginSource { page }, Screen::PluginPlayer { page }] {
            assert!(!screen.is_browse(), "{screen:?}");
            assert!(!screen.is_rail_destination(), "{screen:?}");
            assert_eq!(screen.rail_entry(), None, "{screen:?}");
        }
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

    mod drop_lost {
        use super::*;

        const SECTION: Screen = Screen::PluginSection { page: PageId::new(7) };
        const CARD: Screen = Screen::PluginPage { page: PageId::new(8) };
        const MOVIE: Screen = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) };
        const SOURCE: Screen = Screen::Source { kind: MediaKind::Movie, id: TmdbId::new(1) };

        fn on(widget: &str) -> FocusMark {
            FocusMark { focused: Some(egui::Id::new(widget)), ..FocusMark::default() }
        }

        fn marks(nav: &Nav) -> Vec<FocusMark> {
            nav.stack.iter().map(|visit| visit.focus).collect()
        }

        /// Each screen has the focus on a widget named by its place in the stack.
        fn nav_of(screens: &[Screen]) -> Nav {
            let mut nav = Nav::new();
            nav.mark_focus(on("0"));

            for (index, screen) in screens.iter().enumerate() {
                nav.push(*screen);
                nav.mark_focus(on(&(index + 1).to_string()));
            }

            nav
        }

        #[test]
        fn a_lost_screen_leaves_from_the_middle_with_its_focus() {
            let mut nav = nav_of(&[SECTION, CARD]);

            let lost = nav.drop_lost(|screen| screen == SECTION);

            assert_eq!(lost, [SECTION]);
            assert_eq!(nav.screens(), [Screen::Home, CARD]);
            assert_eq!(marks(&nav), [on("0"), on("2")]);
        }

        #[test]
        fn the_same_page_on_both_sides_of_a_lost_screen_stays_once() {
            let mut nav = nav_of(&[MOVIE, SOURCE, MOVIE]);

            nav.drop_lost(|screen| screen == SOURCE);

            assert_eq!(nav.screens(), [Screen::Home, MOVIE]);
            assert_eq!(marks(&nav), [on("0"), on("3")]);
        }

        #[test]
        fn home_stays_whatever_is_lost() {
            let mut nav = nav_of(&[SECTION]);

            nav.drop_lost(|_| true);

            assert_eq!(nav.screens(), [Screen::Home]);
            assert_eq!(marks(&nav), [on("0")]);
        }

        #[test]
        fn forward_skips_a_lost_screen() {
            let mut nav = nav_of(&[MOVIE, SOURCE]);
            nav.pop();
            nav.pop();

            let lost = nav.drop_lost(|screen| screen == SOURCE);
            nav.forward();
            nav.forward();

            assert_eq!(lost, [SOURCE]);
            assert_eq!(nav.screens(), [Screen::Home, MOVIE]);
        }

        #[test]
        fn forward_never_leads_from_a_page_to_the_same_page() {
            let mut nav = nav_of(&[MOVIE, SOURCE, MOVIE]);
            nav.pop();
            nav.pop();

            nav.drop_lost(|screen| screen == SOURCE);
            nav.forward();

            assert_eq!(nav.screens(), [Screen::Home, MOVIE]);
        }
    }

    mod forward {
        use super::*;

        const FIRST: Screen = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(1) };
        const SECOND: Screen = Screen::Media { kind: MediaKind::Movie, id: TmdbId::new(2) };

        #[test]
        fn returns_to_what_back_has_left_one_by_one() {
            let mut nav = Nav::new();
            nav.push(FIRST);
            nav.push(SECOND);
            nav.pop();
            nav.pop();

            nav.forward();
            assert_eq!(nav.current(), FIRST);

            nav.forward();
            assert_eq!(nav.current(), SECOND);

            nav.forward();
            assert_eq!(nav.screens(), [Screen::Home, FIRST, SECOND]);
        }

        #[test]
        fn brings_the_focus_back() {
            let poster = FocusMark { focused: Some(egui::Id::new("poster")), ..FocusMark::default() };
            let mut nav = Nav::new();
            nav.push(Screen::Library);
            nav.mark_focus(poster);
            nav.pop();

            nav.forward();

            assert_eq!(nav.focus_mark(), poster);
        }

        #[test]
        fn a_new_screen_takes_the_place_of_what_was_left() {
            let mut nav = Nav::new();
            nav.push(FIRST);
            nav.pop();

            nav.push(SECOND);
            nav.forward();

            assert_eq!(nav.screens(), [Screen::Home, SECOND]);
        }

        #[test]
        fn never_returns_to_the_player() {
            let mut nav = Nav::new();
            nav.push(FIRST);
            nav.push(Screen::Player { kind: MediaKind::Movie, id: TmdbId::new(1) });

            nav.pop();
            nav.forward();

            assert_eq!(nav.current(), FIRST);
        }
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

            assert_eq!(nav.screens(), [Screen::Home]);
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
