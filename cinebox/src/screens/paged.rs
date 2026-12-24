//! Grids of tiles and their pages, shared by every screen that shows a list as one.

use std::collections::HashSet;
use std::future::Future;

use cinebox_core::CatalogItem;
use cinebox_plugins::CardShape;
use cinebox_tmdb::CatalogPage;
use egui::{AsIdSalt, Sense, Ui, Vec2, vec2};
use egui_async::Bind;
use rust_i18n::t;

use super::tile::{self, Tiled};
use crate::app::nav::{NavAction, SettingsPage};
use crate::i18n::errors::UserError;
use crate::services::Services;
use crate::services::jobs::JobError;
use crate::theme::Theme;
use crate::widgets::lazy_grid::{LazyGrid, Refocus, Seen};
use crate::widgets::page_state::{self, ErrorChoice};
use crate::widgets::poster::{self, TileLook};
use crate::widgets::scroll::{self, Start};
use crate::widgets::{self, text};

const GRID_GAP: Vec2 = Vec2::splat(12.0);

/// A list may keep promising more pages and give nothing new on any of them. After so many in a row it has ended.
const MAX_BARREN_PAGES: u32 = 10;

/// Infinite grid of tiles over one list.
pub(super) struct PagedGrid<T> {
    pub items: Vec<T>,
    next_page: u32,
    has_more: bool,
    is_loading: bool,
    /// Pages in a row that brought nothing new.
    barren_pages: u32,
    page: Bind<GridPage<T>, JobError>,
    /// How many items there were after each page.
    page_ends: Vec<usize>,
    /// As of the last frame.
    seen: Seen,
    /// Since the last frame.
    moved: Option<Moved>,
}

/// What keeps the user's place in a grid whose items have changed places.
#[derive(Debug, Clone, Copy)]
struct Moved {
    refocus: Option<Refocus>,

    /// How much farther down everything is now.
    down: f32,
}

/// One page of a list, whoever has the list.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct GridPage<T> {
    /// May be empty even when there are more pages.
    pub items: Vec<T>,

    /// Starts at 1.
    pub number: u32,

    pub rest: Rest,
}

/// What a list has after a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rest {
    Nothing,

    /// As many pages as the list has counted, so it ends by itself.
    Counted,

    /// At least one page, by the word of a list that does not count them.
    Promised,
}

impl<T> GridPage<T> {
    pub(super) fn map<U>(self, make: impl FnMut(T) -> U) -> GridPage<U> {
        let Self { items, number, rest } = self;

        GridPage { items: items.into_iter().map(make).collect(), number, rest }
    }
}

impl From<CatalogPage> for GridPage<CatalogItem> {
    fn from(page: CatalogPage) -> Self {
        let rest = if page.page < page.total_pages { Rest::Counted } else { Rest::Nothing };

        Self { items: page.items, number: page.page, rest }
    }
}

impl<T: 'static> Default for PagedGrid<T> {
    fn default() -> Self {
        let mut page = Bind::new(true);
        // Without it a load goes on after [`PagedGrid::cancel`], and nobody waits for it.
        page.set_abort(true);

        Self {
            items: Vec::new(),
            next_page: 1,
            has_more: true,
            is_loading: false,
            barren_pages: 0,
            page,
            page_ends: Vec::new(),
            seen: Seen::default(),
            moved: None,
        }
    }
}

/// Where the items of a [`PagedGrid::seeded`] grid come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// A TMDB list: the grid pages on after the seed.
    Remote,

    /// A local list: the seed is all there is.
    Local,
}

/// How [`PagedGrid::ui`] lays out its scroll.
pub(super) struct GridView<S, H> {
    pub scroll_salt: S,
    /// This frame starts at the top of the scroll.
    pub is_scroll_reset: bool,
    /// Drawn above the grid, inside the scroll.
    pub header: H,
    /// Of every tile.
    pub shape: CardShape,
    /// The caller loads the first pages once more, to replace the grid with them. Until then the grid asks for no page
    /// after them, and its end says that more is on its way.
    pub is_renewing: bool,
}

/// How [`tile_grid`] lays out its tiles.
#[derive(Debug, Clone, Copy)]
pub(super) struct GridStyle {
    /// Of every tile.
    pub shape: CardShape,

    /// Between the tiles, except on a phone, where every grid ends flush with the width.
    pub gap: Vec2,

    /// As in [`LazyGrid`].
    pub refocus: Option<Refocus>,
}

pub(super) struct GridOut {
    pub action: Option<NavAction>,
    /// Caller should [`PagedGrid::request`] the next page.
    pub is_page_wanted: bool,
}

impl Default for GridStyle {
    fn default() -> Self {
        Self { shape: CardShape::Poster, gap: GRID_GAP, refocus: None }
    }
}

impl<T: Tiled + Send + 'static> PagedGrid<T> {
    /// Start from items already shown elsewhere (a Home shelf).
    pub(super) fn seeded(items: Vec<T>, source: Source) -> Self {
        let next_page = if items.is_empty() { 1 } else { 2 };
        let has_more = source == Source::Remote;
        let page_ends = if items.is_empty() { Vec::new() } else { vec![items.len()] };

        Self { items, next_page, has_more, page_ends, ..Self::default() }
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn is_loading(&self) -> bool {
        self.is_loading
    }

    pub(super) fn has_more(&self) -> bool {
        self.has_more
    }

    /// The error of the last page load, kept until [`Self::retry`].
    pub(super) fn error(&mut self) -> Option<&JobError> {
        self.page.err_ref()
    }

    pub(super) fn retry(&mut self) {
        self.page.clear();
        self.is_loading = false;
    }

    /// Stops the page on its way, if one is. The grid asks for it again once it is shown again.
    pub(super) fn cancel(&mut self) {
        if self.is_loading {
            self.retry();
        }
    }

    /// The number of the page after those it has.
    pub(super) fn next_page(&self) -> u32 {
        self.next_page
    }

    /// How many pages it has.
    pub(super) fn page_count(&self) -> usize {
        self.page_ends.len()
    }

    /// How many pages, from the first one on, hold everything that was near the view in the last frame.
    pub(super) fn pages_to_view(&self) -> usize {
        let before = self.page_ends.partition_point(|end| *end < self.seen.near.end);

        self.page_count().min(before + 1)
    }

    /// Whether the last frame showed where the grid begins.
    pub(super) fn is_at_top(&self) -> bool {
        self.seen.top.is_none()
    }

    /// The item that the user is at.
    pub(super) fn place(&self) -> Option<&T> {
        self.items.get(self.seen.place()?)
    }

    /// Adds what comes after its own items in `old`, and goes on from the last page of that. Nothing if it is all there
    /// is, or if the two have no item in common.
    pub(super) fn keep_rest_of(&mut self, old: &Self)
    where
        T: Clone,
    {
        let place_in_old = |item: &T| old.items.iter().position(|known| known.id() == item.id());
        let last = self.items.iter().rev().find_map(place_in_old).filter(|_| self.has_more);
        let Some(last) = last else { return };

        extend_unique(&mut self.items, old.items[last + 1..].to_vec());
        self.page_ends.push(self.items.len());
        self.next_page = old.next_page;
        self.has_more = old.has_more;
        self.barren_pages = old.barren_pages;
    }

    /// Goes on from where the user is in `old`: the item with the focus keeps it, and what is in view stays there. A
    /// grid that begins in view shows what is new at its beginning.
    pub(super) fn take_place_of(&mut self, old: &Self) {
        let position = |cell: usize| {
            let item = old.items.get(cell)?.id();

            self.items.iter().position(|new| new.id() == item)
        };

        let seen = &old.seen;
        let refocus = seen.focused.and_then(|from| Some(Refocus { from, to: position(from.index)? }));
        let place = seen.place().filter(|_| seen.top.is_some());
        let down = place.and_then(|from| Some(seen.way_down(from, position(from)?)));

        self.moved = Some(Moved { refocus, down: down.unwrap_or_default() });
    }

    /// Start loading the next page unless one is already in flight or the list has ended.
    pub(super) fn request<P, Fut>(&mut self, load: impl FnOnce(u32) -> Fut)
    where
        P: Into<GridPage<T>>,
        Fut: Future<Output = Result<P, JobError>> + Send + 'static,
    {
        if self.is_loading || !self.has_more {
            return;
        }

        self.is_loading = true;
        let page = self.next_page;
        let _ = self.page.read_or_request(|| {
            let loading = load(page);

            async move { loading.await.map(Into::into) }
        });
    }

    /// Append a page that finished loading. A failed load stays in place until [`Self::retry`].
    pub(super) fn take_page(&mut self) {
        if self.page.is_err() {
            self.is_loading = false;
            return;
        }

        let Some(page) = self.page.take_ok() else { return };

        self.is_loading = false;
        self.apply_page(page);
    }

    /// Header, then the grid (or its loading, error, or empty state), all in one scroll.
    pub(super) fn ui<S, H>(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme, view: GridView<S, H>) -> GridOut
    where
        S: AsIdSalt,
        H: FnOnce(&mut Ui),
    {
        self.take_page();

        let error = self.error().map(UserError::from);
        let moved = self.moved.take();
        let start = match moved {
            _ if view.is_scroll_reset => Start::Top,
            Some(Moved { down, .. }) if down != 0.0 => Start::Shifted(down),
            Some(_) | None => Start::Kept,
        };
        let mut is_near_end = false;
        let mut is_retry_clicked = false;
        let mut action = None;

        scroll::page_at(ui, view.scroll_salt, start, |ui| {
            (view.header)(ui);
            if self.items.is_empty() {
                let is_pending = self.is_loading || self.has_more;
                let choice = empty_grid(ui, theme, error.as_ref(), is_pending);
                is_retry_clicked = choice == Some(ErrorChoice::Retry);
                action = choice.and_then(ErrorChoice::nav);
                return;
            }

            let refocus = moved.and_then(|moved| moved.refocus);
            let style = GridStyle { shape: view.shape, refocus, ..GridStyle::default() };
            let grid = seen_grid(ui, svc, theme, &self.items, style);
            action = grid.pressed.map(Tiled::open);
            self.seen = grid.seen;
            is_near_end = is_end_in_view(ui);

            if let Some(error) = &error {
                let choice = error_row(ui, theme, error);
                is_retry_clicked = choice == Some(ErrorChoice::Retry);
                action = choice.and_then(ErrorChoice::nav).or(action.take());
                return;
            }

            if self.is_loading || (view.is_renewing && self.has_more) {
                loading_row(ui, theme);
            }
        });

        if is_retry_clicked {
            self.retry();
        }

        if self.is_loading {
            ui.ctx().request_repaint();
        }

        let wants_more = self.items.is_empty() || is_near_end;
        let is_free = !self.is_loading && !view.is_renewing;
        let can_load = self.has_more && is_free && error.is_none() && !is_retry_clicked;

        GridOut { action, is_page_wanted: wants_more && can_load }
    }

    /// Adds what a page has that is not there yet.
    pub(super) fn apply_page(&mut self, page: impl Into<GridPage<T>>) {
        let GridPage { items, number, rest } = page.into();
        let added = extend_unique(&mut self.items, items);
        self.page_ends.push(self.items.len());
        self.barren_pages = if added == 0 { self.barren_pages + 1 } else { 0 };

        let seen = number.max(self.next_page);
        self.next_page = seen.saturating_add(1);
        self.has_more = match rest {
            Rest::Nothing => false,
            Rest::Counted => true,
            Rest::Promised => self.barren_pages < MAX_BARREN_PAGES,
        };
    }
}

/// How many of `incoming` were not there yet and are now.
fn extend_unique<T: Tiled>(items: &mut Vec<T>, incoming: Vec<T>) -> usize {
    let mut seen: HashSet<_> = items.iter().map(Tiled::id).collect();
    let is_new: Vec<bool> = incoming.iter().map(|item| seen.insert(item.id())).collect();
    drop(seen);

    let known = items.len();
    let new_items = incoming.into_iter().zip(is_new).filter_map(|(item, is_new)| is_new.then_some(item));
    items.extend(new_items);

    items.len() - known
}

/// `Some` for the tile pressed this frame.
pub(super) fn tile_grid<'a, T: Tiled>(
    ui: &mut Ui,
    svc: &Services,
    theme: &Theme,
    items: &'a [T],
    style: GridStyle,
) -> Option<&'a T> {
    seen_grid(ui, svc, theme, items, style).pressed
}

/// What came of a frame of a grid.
struct GridFrame<'a, T> {
    /// The tile pressed this frame.
    pressed: Option<&'a T>,

    seen: Seen,
}

fn seen_grid<'a, T: Tiled>(
    ui: &mut Ui,
    svc: &Services,
    theme: &Theme,
    items: &'a [T],
    style: GridStyle,
) -> GridFrame<'a, T> {
    let GridStyle { shape, gap, refocus } = style;
    let fit = poster::grid_fit(ui.ctx(), theme, shape, ui.available_width());
    let scale = fit.map_or_else(|| poster::card_scale(ui.available_width()), |fit| fit.scale);
    let look = TileLook { posters: svc.posters(), shape, scale };
    let gap = fit.map_or(gap, |fit| vec2(fit.gap, fit.row_gap));

    let cell = poster::tile_size(ui, theme, look);
    let grid = LazyGrid { count: items.len(), cell, gap, margin: poster::LOAD_MARGIN, refocus };
    let mut pressed = None;

    let add = |cell_ui: &mut Ui, index: usize| {
        let item = &items[index];
        if tile::show(cell_ui, svc, theme, item, look) {
            pressed = Some(item);
        }
    };

    let seen = match fit {
        Some(fit) => grid.in_columns(ui, fit.columns, add),
        None => grid.wrapped(ui, add),
    };

    GridFrame { pressed, seen }
}

/// Whether the bottom of the grid is inside the load window, so the next page should start.
pub(super) fn is_end_in_view(ui: &mut Ui) -> bool {
    let size = vec2(ui.available_width(), 1.0);
    let (sentinel, _) = ui.allocate_exact_size(size, Sense::hover());

    poster::in_load_window(ui, sentinel)
}

pub(super) fn loading_row(ui: &mut Ui, theme: &Theme) {
    ui.add_space(16.0);
    ui.vertical_centered(|ui| {
        ui.add(egui::Spinner::new().size(28.0).color(theme.muted));
    });
}

/// Inline load error under a grid; `true` when retry was clicked.
pub(super) fn retry_row(ui: &mut Ui, theme: &Theme, message: &str) -> bool {
    error_line(ui, theme, message);

    page_state::retry_button(ui, theme)
}

/// A [`retry_row`] that leads to the settings of the plugins too, when they can fix the error.
fn error_row(ui: &mut Ui, theme: &Theme, error: &UserError) -> Option<ErrorChoice> {
    let message = error.summary();

    if error.fix != Some(SettingsPage::Plugins) {
        return retry_row(ui, theme, &message).then_some(ErrorChoice::Retry);
    }

    error_line(ui, theme, &message);

    let row = ui.horizontal_wrapped(|ui| {
        let is_fix = page_state::fix_button(ui, theme, SettingsPage::Plugins);
        let is_retry = page_state::retry_button(ui, theme);

        (is_fix, is_retry)
    });

    match row.inner {
        (true, _) => Some(ErrorChoice::Fix(SettingsPage::Plugins)),
        (false, true) => Some(ErrorChoice::Retry),
        (false, false) => None,
    }
}

fn error_line(ui: &mut Ui, theme: &Theme, message: &str) {
    ui.add_space(12.0);
    ui.label(text::error(theme, message));
    ui.add_space(8.0);
}

/// A grid with no tiles yet: the spinner while the first page is on its way,
/// the error with its buttons, or that nothing was found.
pub(super) fn empty_grid(
    ui: &mut Ui,
    theme: &Theme,
    error: Option<&UserError>,
    is_pending: bool,
) -> Option<ErrorChoice> {
    if let Some(error) = error {
        return page_state::error_page(ui, theme, error);
    }

    if is_pending {
        widgets::page_spinner(ui, theme);
        return None;
    }

    widgets::empty_page(ui, theme, t!("catalog.empty").as_ref(), None);
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::title::{PluginCard, plugin_card};
    use cinebox_core::{MediaKind, TmdbId};

    fn movie(id: u32, title: &str) -> CatalogItem {
        CatalogItem {
            id: TmdbId::new(id),
            kind: MediaKind::Movie,
            title: title.to_owned(),
            year: Some(2024),
            vote: None,
            poster_path: None,
        }
    }

    #[test]
    fn apply_page_appends_unique_and_advances() {
        let mut grid = PagedGrid { items: vec![movie(1, "A")], next_page: 2, ..PagedGrid::default() };
        let page = CatalogPage { items: vec![movie(1, "A"), movie(2, "B")], page: 2, total_pages: 5 };

        grid.apply_page(page);

        assert_eq!(grid.items.len(), 2);
        assert_eq!(grid.items[1].title, "B");
        assert_eq!(grid.next_page, 3);
        assert!(grid.has_more);
    }

    #[test]
    fn seeded_grid_resumes_at_page_two() {
        let grid = PagedGrid::seeded(vec![movie(1, "A")], Source::Remote);

        assert_eq!(grid.next_page, 2);
    }

    #[test]
    fn local_seed_does_not_page() {
        let grid = PagedGrid::seeded(vec![movie(1, "A")], Source::Local);

        assert!(!grid.has_more);
    }

    /// Pages that all promise another one, asked for until the grid wants no more. How many it took.
    fn pages_until_the_end(grid: &mut PagedGrid<PluginCard>, page: impl Fn(u32) -> Vec<PluginCard>) -> u32 {
        for asked in 0..1_000 {
            if !grid.has_more() {
                return asked;
            }

            let number = grid.next_page;
            grid.apply_page(GridPage { items: page(number), number, rest: Rest::Promised });
        }

        panic!("the grid keeps asking for pages");
    }

    #[test]
    fn empty_pages_that_promise_more_come_to_an_end() {
        let mut grid = PagedGrid::default();

        assert_eq!(pages_until_the_end(&mut grid, |_| Vec::new()), MAX_BARREN_PAGES);
    }

    #[test]
    fn empty_pages_of_a_counted_list_go_on_to_its_last_page() {
        let mut grid = PagedGrid::<CatalogItem>::default();

        for page in 1..500 {
            grid.apply_page(CatalogPage { items: Vec::new(), page, total_pages: 500 });
        }

        assert!(grid.has_more());
    }

    #[test]
    fn a_page_given_again_and_again_comes_to_an_end() {
        let mut grid = PagedGrid::default();

        let asked = pages_until_the_end(&mut grid, |_| vec![plugin_card("a"), plugin_card("b")]);

        assert_eq!(asked, 1 + MAX_BARREN_PAGES);
        assert_eq!(grid.items.len(), 2);
    }

    #[test]
    fn a_few_empty_pages_do_not_end_a_list() {
        let mut grid = PagedGrid::default();
        let has_cards = |page: u32| page.is_multiple_of(MAX_BARREN_PAGES) && page <= 30;
        let cards = |page: u32| if has_cards(page) { vec![plugin_card(&page.to_string())] } else { vec![] };

        pages_until_the_end(&mut grid, cards);

        assert_eq!(grid.items.len(), 3);
    }

    #[test]
    fn a_card_repeated_on_its_own_page_is_shown_once() {
        let mut grid = PagedGrid::default();

        grid.apply_page(GridPage { items: vec![plugin_card("a"), plugin_card("a")], number: 1, rest: Rest::Nothing });

        assert_eq!(grid.items.len(), 1);
    }

    fn numbered_pages(sizes: &[usize]) -> PagedGrid<PluginCard> {
        let mut grid = PagedGrid::default();
        let mut next = 1;

        for (number, size) in (1..).zip(sizes) {
            let items = (next..next + size).map(|id| plugin_card(&id.to_string())).collect();
            next += size;
            grid.apply_page(GridPage { items, number, rest: Rest::Promised });
        }

        grid
    }

    fn ids(grid: &PagedGrid<PluginCard>) -> Vec<&str> {
        grid.items.iter().map(|card| card.item.as_str()).collect()
    }

    #[test]
    fn the_pages_near_the_view_are_counted_from_the_first() {
        let mut grid = numbered_pages(&[2, 0, 1, 5]);

        for (near, pages) in [(0, 1), (2, 1), (3, 3), (4, 4), (8, 4)] {
            grid.seen.near = 0..near;

            assert_eq!(grid.pages_to_view(), pages, "{near} items near the view");
        }
    }

    #[test]
    fn the_rest_of_an_old_list_comes_after_the_last_item_of_both() {
        let old = numbered_pages(&[1; 6]);
        let mut new = PagedGrid::default();
        let items = ["9", "5", "1", "2"].map(plugin_card).to_vec();
        new.apply_page(GridPage { items, number: 1, rest: Rest::Promised });

        new.keep_rest_of(&old);

        assert_eq!(ids(&new), ["9", "5", "1", "2", "3", "4", "6"]);
        assert_eq!(new.next_page, 7);
    }

    #[test]
    fn a_list_that_has_ended_gets_no_rest_of_the_old_one() {
        let old = numbered_pages(&[1; 6]);
        let mut new = PagedGrid::default();
        new.apply_page(GridPage { items: vec![plugin_card("1")], number: 1, rest: Rest::Nothing });

        new.keep_rest_of(&old);

        assert_eq!(ids(&new), ["1"]);
    }

    #[test]
    fn apply_page_stops_on_last_page() {
        let mut grid = PagedGrid { next_page: 3, ..PagedGrid::default() };
        let page = CatalogPage { items: vec![movie(9, "Z")], page: 3, total_pages: 3 };

        grid.apply_page(page);

        assert!(!grid.has_more);
        assert_eq!(grid.next_page, 4);
    }
}
