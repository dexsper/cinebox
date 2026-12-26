//! Discover: a TMDB `discover` grid scoped to one section, with a sort and genre, decade, rating and status filters.

pub(super) mod strip;

use cinebox_core::{CatalogItem, MediaKind, Section, UiLanguage};
use cinebox_plugins::CardShape;
use cinebox_tmdb::{Date, DiscoverQuery, DiscoverSort, SeriesStatus, genres_for};
use egui::{Response, RichText, Ui};
use rust_i18n::t;

use super::gate;
use crate::app::nav::NavAction;
use crate::screens::paged::{GridView, PagedGrid};
use crate::services::Services;
use crate::services::jobs;
use crate::theme::Theme;
use crate::widgets::combo::Choices;
use crate::widgets::drawer::Overlay;
use crate::widgets::filters::{self, Status};
use crate::widgets::{chips, focus, heading, text, toggle};

const RATINGS: [u8; 3] = [6, 7, 8];
/// Rating filters without a vote floor surface titles rated by a handful of people.
const RATING_FILTER_MIN_VOTES: u32 = 50;

/// What the grid opens with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiscoverEntry {
    Titles,

    /// The drawer over them, for the user to choose first.
    Filters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decade {
    From(i32),
    Before1980,
}

impl Decade {
    pub(crate) const ALL: [Self; 6] =
        [Self::From(2020), Self::From(2010), Self::From(2000), Self::From(1990), Self::From(1980), Self::Before1980];

    fn range(self) -> (Option<Date>, Option<Date>) {
        match self {
            Self::From(year) => (Some(Date::jan1(year)), Some(Date::dec31(year + 9))),
            Self::Before1980 => (None, Some(Date::dec31(1979))),
        }
    }

    fn label(self) -> String {
        match self {
            Self::From(year) => t!("discover.decade_n", year = year).into_owned(),
            Self::Before1980 => t!("discover.earlier").into_owned(),
        }
    }
}

/// User-chosen filters. Section scoping (animation, anime language) is added by [`Self::query`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DiscoverFilters {
    pub kind: MediaKind,
    pub genres: Vec<u32>,
    pub decade: Option<Decade>,
    pub min_vote: Option<u8>,
    /// Only for series.
    pub is_ended_only: bool,
    pub sort: DiscoverSort,
}

/// A filter that only the drawer sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrawerFilter {
    Decade(Decade),
    MinVote(u8),
    EndedOnly,
}

impl DrawerFilter {
    fn label(self) -> String {
        match self {
            Self::Decade(decade) => decade.label(),
            Self::MinVote(vote) => vote_label(vote),
            Self::EndedOnly => t!("discover.ended_only").into_owned(),
        }
    }
}

impl DiscoverFilters {
    pub(crate) fn new(kind: MediaKind) -> Self {
        Self {
            kind,
            genres: Vec::new(),
            decade: None,
            min_vote: None,
            is_ended_only: false,
            sort: DiscoverSort::Popular,
        }
    }

    pub(crate) fn with_genre(kind: MediaKind, genre: u32) -> Self {
        Self { genres: vec![genre], ..Self::new(kind) }
    }

    pub(crate) fn query(&self, section: Section) -> DiscoverQuery {
        let mut query = DiscoverQuery::for_section(section, self.kind);
        query.genres.extend_from_slice(&self.genres);
        query.sort = self.sort;

        if let Some(decade) = self.decade {
            (query.released_from, query.released_to) = decade.range();
        }

        if let Some(vote) = self.min_vote {
            query.vote_min = Some(f32::from(vote));
            query.vote_count_min = Some(RATING_FILTER_MIN_VOTES);
        }

        if self.is_ended_only && self.kind == MediaKind::Tv {
            query.status = Some(SeriesStatus::Ended);
        }

        query
    }

    /// The ones that are set, in the order of the drawer.
    fn in_drawer(&self) -> impl Iterator<Item = DrawerFilter> {
        let decade = self.decade.map(DrawerFilter::Decade);
        let min_vote = self.min_vote.map(DrawerFilter::MinVote);
        let ended_only = self.is_ended_only.then_some(DrawerFilter::EndedOnly);

        [decade, min_vote, ended_only].into_iter().flatten()
    }

    fn remove(&mut self, filter: DrawerFilter) {
        match filter {
            DrawerFilter::Decade(_) => self.decade = None,
            DrawerFilter::MinVote(_) => self.min_vote = None,
            DrawerFilter::EndedOnly => self.is_ended_only = false,
        }
    }

    /// What Reset leaves: the kind and the sort are no filters.
    fn cleared(&self) -> Self {
        Self { sort: self.sort, ..Self::new(self.kind) }
    }

    /// Drop choices the current kind cannot use (TV genres differ; TV has no box office; films have no end).
    fn fit_kind(&mut self) {
        let offered = genres_for(self.kind);
        self.genres.retain(|genre| offered.contains(genre));

        if !DiscoverSort::available(self.kind).contains(&self.sort) {
            self.sort = DiscoverSort::Popular;
        }

        self.is_ended_only &= self.kind == MediaKind::Tv;
    }
}

pub(crate) struct DiscoverScreen {
    section: Option<Section>,
    filters: DiscoverFilters,
    grid: PagedGrid<CatalogItem>,
    drawer: Overlay,
    lang: Option<UiLanguage>,
    is_scroll_reset: bool,
}

impl Default for DiscoverScreen {
    fn default() -> Self {
        Self {
            section: None,
            filters: DiscoverFilters::new(MediaKind::Movie),
            grid: PagedGrid::default(),
            drawer: Overlay::default(),
            lang: None,
            is_scroll_reset: false,
        }
    }
}

impl DiscoverScreen {
    pub(crate) fn open(&mut self, section: Section, filters: DiscoverFilters, entry: DiscoverEntry, now: f64) {
        self.seed(section, filters);

        if entry == DiscoverEntry::Filters {
            self.drawer.begin_open(now);
        }
    }

    fn seed(&mut self, section: Section, filters: DiscoverFilters) {
        self.section = Some(section);
        self.filters = filters;
        self.grid.reset();
        self.drawer.snap_shut();
        self.is_scroll_reset = true;
    }

    pub(crate) fn has_open_filters(&self) -> bool {
        self.drawer.is_open()
    }

    /// Escape / Back closes the filter drawer first.
    pub(crate) fn on_back(&mut self, now: f64) -> bool {
        self.drawer.on_back(now)
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme, section: Section) -> Option<NavAction> {
        if let Some(problem) = gate::tmdb_key_problem(&svc.settings) {
            return gate::tmdb_key(ui, theme, problem);
        }

        if self.section != Some(section) {
            self.seed(section, DiscoverFilters::new(section.primary_kind()));
        }

        let lang = svc.settings.general.language;
        if self.lang.is_some_and(|seen| seen != lang) {
            self.grid.reset();
        }

        self.lang = Some(lang);
        let before = self.filters.clone();
        let filters = &mut self.filters;

        let drawer = &mut self.drawer;
        let view = GridView {
            scroll_salt: ("discover-page", section.as_key()),
            is_scroll_reset: std::mem::take(&mut self.is_scroll_reset),
            header: |header_ui: &mut Ui| header(header_ui, section, filters, drawer, theme),
            shape: CardShape::Poster,
            is_renewing: false,
        };

        let out = self.grid.ui(ui, svc, theme, view);
        let mut overlay = std::mem::take(&mut self.drawer);

        let mut is_close_pressed = false;
        overlay.paint(ui, theme, "cinebox-discover-filters", |ui, theme| {
            is_close_pressed |= filters_drawer(ui, section, &mut self.filters, theme);
        });

        if is_close_pressed {
            overlay.begin_close(ui.input(|i| i.time));
        }

        self.drawer = overlay;
        if self.filters != before {
            self.filters.fit_kind();
            self.grid.reset();
            self.is_scroll_reset = true;
            return out.action;
        }

        if out.is_page_wanted {
            let tmdb = svc.tmdb_ctx();
            let query = self.filters.query(section);
            self.grid.request(move |page| jobs::load_discover_page(tmdb, query, page));
        }

        out.action
    }
}

impl super::LiveTmdb for DiscoverScreen {
    fn forget_live(&mut self) {
        self.lang = None;
        self.grid.reset();
    }
}

fn header(ui: &mut Ui, section: Section, filters: &mut DiscoverFilters, drawer: &mut Overlay, theme: &Theme) {
    ui.add_space(heading::PAGE_TOP);
    ui.horizontal(|ui| {
        ui.label(text::title(theme, t!("discover.title").as_ref(), theme.text_heading));
        ui.label(
            RichText::new(crate::i18n::section_title(section).as_ref())
                .font(theme.title_font(theme.text_heading))
                .color(theme.muted),
        );
    });

    ui.add_space(10.0);
    let opener = strip::show(ui, theme, ("discover-strip", section.as_key()), |ui| {
        let sort = strip::sort_box(ui, theme, filters.kind, Some(filters.sort));
        filters.sort = sort.unwrap_or(filters.sort);

        let opener = drawer_opener(ui, filters, drawer, theme);
        ui.separator();

        if section.kinds().len() > 1 {
            kind_chips(ui, theme, section, &mut filters.kind);
            ui.separator();
        }
        genre_chips(ui, theme, filters);

        opener
    });

    active_filters(ui, filters, &opener, theme);
    ui.add_space(12.0);
}

fn drawer_opener(ui: &mut Ui, filters: &DiscoverFilters, drawer: &mut Overlay, theme: &Theme) -> Response {
    let status = Status { is_open: drawer.is_open(), count: filters.in_drawer().count() };
    let opener = strip::filters_button(ui, theme, status);
    if opener.clicked() {
        drawer.toggle(ui.input(|i| i.time));
    }

    // It may be open from the first frame on, and then nothing on this page has had the focus to give it back to.
    if drawer.is_open() {
        focus::return_behind_popup(&opener);
    }

    opener
}

fn kind_chips(ui: &mut Ui, theme: &Theme, section: Section, kind: &mut MediaKind) {
    for option in section.kinds() {
        let label = crate::i18n::kind_label(*option);
        if chips::chip(ui, theme, label.as_ref(), *kind == *option) {
            *kind = *option;
        }
    }
}

/// "All genres" plus one toggle per genre; lays out in whatever row or wrap the caller opened.
fn genre_chips(ui: &mut Ui, theme: &Theme, filters: &mut DiscoverFilters) {
    let all = t!("discover.all_genres");
    if chips::chip(ui, theme, all.as_ref(), filters.genres.is_empty()) {
        filters.genres.clear();
    }

    for genre in genres_for(filters.kind) {
        let name = crate::i18n::genre_name(*genre);
        let active = filters.genres.contains(genre);
        if chips::chip(ui, theme, name.as_ref(), active) {
            chips::toggle(&mut filters.genres, *genre);
        }
    }
}

/// Removable chips for filters set in the drawer, so they stay visible with it closed.
fn active_filters(ui: &mut Ui, filters: &mut DiscoverFilters, opener: &Response, theme: &Theme) {
    let active: Vec<DrawerFilter> = filters.in_drawer().collect();
    if active.is_empty() {
        return;
    }

    ui.add_space(6.0);
    let labels: Vec<String> = active.iter().map(|filter| filter.label()).collect();
    if let Some(index) = chips::removable_row(ui, theme, &labels, opener) {
        filters.remove(active[index]);
    }
}

fn vote_label(vote: u8) -> String {
    format!("{vote}+")
}

/// `true` when the cross in it was pressed.
fn filters_drawer(ui: &mut Ui, section: Section, filters: &mut DiscoverFilters, theme: &Theme) -> bool {
    let cleared = filters.cleared();
    let is_close_pressed = filters::header(ui, theme, filters, cleared);

    filters::groups(ui, "discover-filters", |ui| {
        if section.kinds().len() > 1 {
            filters::group_label(ui, theme, t!("discover.type").as_ref());
            chips::row(ui, |ui| kind_chips(ui, theme, section, &mut filters.kind));
            filters::rule(ui, theme);
        }

        filters::group_label(ui, theme, t!("discover.genres").as_ref());
        chips::row(ui, |ui| genre_chips(ui, theme, filters));

        filters::rule(ui, theme);
        filters::group_label(ui, theme, t!("discover.decade").as_ref());
        let all_years = t!("discover.all_years");
        chips::row(ui, |ui| {
            let decades = Choices { options: &Decade::ALL, label: Decade::label };
            optional_chips(ui, theme, &mut filters.decade, &all_years, &decades);
        });

        filters::rule(ui, theme);
        filters::group_label(ui, theme, t!("discover.rating").as_ref());
        let any = t!("discover.any");
        chips::row(ui, |ui| {
            let ratings = Choices { options: &RATINGS, label: vote_label };
            optional_chips(ui, theme, &mut filters.min_vote, &any, &ratings);
        });

        if filters.kind == MediaKind::Tv {
            filters::rule(ui, theme);
            toggle::row(ui, theme, &t!("discover.ended_only"), None, &mut filters.is_ended_only);
        }
    });

    is_close_pressed
}

/// "Any" (`any_label`) or one of `options`.
fn optional_chips<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut Option<T>,
    any_label: &str,
    choices: &Choices<'_, T, impl Fn(T) -> String>,
) {
    if chips::chip(ui, theme, any_label, value.is_none()) {
        *value = None;
    }

    for option in choices.options {
        let is_active = *value == Some(*option);
        if chips::chip(ui, theme, &(choices.label)(*option), is_active) {
            *value = Some(*option);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cinebox_tmdb::genre;

    mod fit_kind {
        use super::*;

        #[test]
        fn drops_genres_the_new_kind_does_not_offer() {
            let mut filters = DiscoverFilters::with_genre(MediaKind::Movie, genre::THRILLER);
            filters.kind = MediaKind::Tv;

            filters.fit_kind();

            assert_eq!(filters.genres, [] as [u32; 0]);
        }

        #[test]
        fn replaces_box_office_sort_for_tv() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.sort = DiscoverSort::Revenue;
            filters.kind = MediaKind::Tv;

            filters.fit_kind();

            assert_eq!(filters.sort, DiscoverSort::Popular);
        }

        #[test]
        fn drops_the_status_of_series_for_films() {
            let mut filters = DiscoverFilters { is_ended_only: true, ..DiscoverFilters::new(MediaKind::Tv) };
            filters.kind = MediaKind::Movie;

            filters.fit_kind();

            assert!(!filters.is_ended_only);
        }
    }

    #[test]
    fn the_sort_is_no_filter() {
        let filters = DiscoverFilters { sort: DiscoverSort::Rating, ..DiscoverFilters::new(MediaKind::Tv) };

        assert_eq!(filters.in_drawer().count(), 0);
        assert_eq!(filters.cleared(), filters);
    }

    #[test]
    fn reset_leaves_the_kind_and_the_sort() {
        let sorted = DiscoverFilters { sort: DiscoverSort::Newest, ..DiscoverFilters::new(MediaKind::Tv) };
        let filters = DiscoverFilters {
            genres: vec![genre::COMEDY],
            decade: Some(Decade::Before1980),
            min_vote: Some(8),
            is_ended_only: true,
            ..sorted
        };

        assert_eq!(filters.in_drawer().count(), 3);
        assert_eq!(filters.cleared(), sorted);
    }

    mod query {
        use super::*;

        #[test]
        fn keeps_section_scope_alongside_user_genres() {
            let filters = DiscoverFilters::with_genre(MediaKind::Tv, genre::COMEDY);

            let query = filters.query(Section::Anime);

            assert_eq!(query.genres, vec![genre::ANIMATION, genre::COMEDY]);
        }

        #[test]
        fn decade_sets_release_window() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.decade = Some(Decade::From(1990));

            let query = filters.query(Section::Movies);

            assert_eq!((query.released_from, query.released_to), (Some(Date::jan1(1990)), Some(Date::dec31(1999))));
        }

        #[test]
        fn rating_filter_adds_vote_floor() {
            let mut filters = DiscoverFilters::new(MediaKind::Movie);
            filters.min_vote = Some(7);

            let query = filters.query(Section::Movies);

            assert_eq!(query.vote_count_min, Some(RATING_FILTER_MIN_VOTES));
        }

        #[test]
        fn ended_series_are_asked_for_in_every_section_with_series() {
            let filters = DiscoverFilters { is_ended_only: true, ..DiscoverFilters::new(MediaKind::Tv) };

            for section in [Section::Tv, Section::Cartoons, Section::Anime] {
                assert_eq!(filters.query(section).status, Some(SeriesStatus::Ended), "{section:?}");
            }
        }

        #[test]
        fn films_are_asked_for_whatever_their_status() {
            let filters = DiscoverFilters { is_ended_only: true, ..DiscoverFilters::new(MediaKind::Movie) };

            assert_eq!(filters.query(Section::Cartoons).status, None);
        }
    }
}
