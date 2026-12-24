//! Rows of tiles that scroll sideways, under a heading that opens the whole list or only names the row.

use cinebox_core::{CatalogItem, HomeRowId, LibraryList, ListStatus};
use cinebox_plugins::CardShape;
use cinebox_tmdb::ShelfId;
use egui::{Align2, AsIdSalt, FontId, RichText, Sense, Ui, WidgetInfo, WidgetType, vec2};
use egui_material_icons::icons::ICON_CHEVRON_RIGHT;
use rust_i18n::t;

use super::tile::{self, Tiled};
use crate::app::nav::NavAction;
use crate::services::Services;
use crate::theme::Theme;
use crate::title::TitleCard;
use crate::widgets::button::pointing;
use crate::widgets::heading;
use crate::widgets::lazy_grid::{FocusedCell, LazyGrid, Refocus};
use crate::widgets::poster::{self, TileLook};
use crate::widgets::scroll;
use crate::widgets::text;

const HEADING_ICON_GAP: f32 = 4.0;

/// All tiles are built, however far past the view, and all are posters.
const POSTERS: RowStyle = RowStyle { shape: CardShape::Poster, margin: f32::INFINITY, refocus: None };

/// A titled, horizontally scrolled row of cards.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CardRow<'a, T, S> {
    pub title: &'a str,
    pub salt: S,
    pub items: &'a [T],
}

/// What came of a frame of a row.
#[derive(Debug)]
pub(super) struct RowFrame<'a, T> {
    /// The tile pressed this frame.
    pub pressed: Option<&'a T>,

    /// `None` also for a row that builds all its tiles.
    pub focused: Option<FocusedCell>,
}

/// A row of posters under a heading.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shelf<'a, T = CatalogItem> {
    pub id: ShelfId,
    pub items: &'a [T],
    /// Why the row could not be loaded, shown next to whatever items it still has.
    pub error: Option<&'a str>,
}

pub(crate) fn shelf<T>(ui: &mut Ui, shelf: &Shelf<'_, T>, svc: &Services, theme: &Theme) -> Option<NavAction>
where
    T: Tiled + Clone,
    TitleCard: From<T>,
{
    let &Shelf { id, items, error } = shelf;
    let heading_top = ui.cursor().top();
    ui.add_space(12.0);

    let is_heading_clicked = shelf_heading(ui, crate::i18n::shelf_title(id).as_ref(), theme);
    let heading_action = is_heading_clicked.then(|| open_shelf(id, cards_of(items)));

    if let Some(error) = error {
        let text = RichText::new(t!("catalog.shelf_failed")).size(theme.text_small);
        ui.label(text.color(theme.err)).on_hover_text(error);
    }

    if items.is_empty() {
        if error.is_none() {
            ui.label(text::note(theme, t!("catalog.empty").as_ref()));
        }

        return heading_action;
    }

    let salt = ("shelf", id.as_key());
    let row = TileRow { salt, heading_top, items, style: POSTERS };
    let pressed = tile_row(ui, row, svc, theme).pressed;

    heading_action.or(pressed.map(Tiled::open))
}

/// A shelf of posters whose heading opens nothing. Shows nothing when it is empty; `Some` for the tile pressed this
/// frame.
pub(crate) fn titled_shelf<'a, T: Tiled>(
    ui: &mut Ui,
    row: &CardRow<'a, T, impl AsIdSalt + Copy>,
    svc: &Services,
    theme: &Theme,
) -> Option<&'a T> {
    row_under_title(ui, row, POSTERS, svc, theme).pressed
}

/// A shelf in the section of a plugin: as [`titled_shelf`], but in the shape of its first tile, and it builds only the
/// tiles near the view, for there may be many shelves with a lot on each.
pub(super) fn section_shelf<'a, T: Tiled>(
    ui: &mut Ui,
    row: &CardRow<'a, T, impl AsIdSalt + Copy>,
    refocus: Option<Refocus>,
    svc: &Services,
    theme: &Theme,
) -> RowFrame<'a, T> {
    let shape = tile::shape_of(row.items);

    row_under_title(ui, row, RowStyle { shape, margin: poster::LOAD_MARGIN, refocus }, svc, theme)
}

fn row_under_title<'a, T: Tiled>(
    ui: &mut Ui,
    row: &CardRow<'a, T, impl AsIdSalt + Copy>,
    style: RowStyle,
    svc: &Services,
    theme: &Theme,
) -> RowFrame<'a, T> {
    let &CardRow { title, salt, items } = row;
    if items.is_empty() {
        return RowFrame { pressed: None, focused: None };
    }

    let heading_top = ui.cursor().top();
    heading::section(ui, theme, title);

    tile_row(ui, TileRow { salt, heading_top, items, style }, svc, theme)
}

/// The tiles of a shelf whose heading, already shown, began at `heading_top`.
struct TileRow<'a, T, S> {
    salt: S,
    heading_top: f32,
    items: &'a [T],
    style: RowStyle,
}

#[derive(Debug, Clone, Copy)]
struct RowStyle {
    /// Of every tile.
    shape: CardShape,
    /// As in [`LazyGrid`].
    margin: f32,
    /// As in [`LazyGrid`].
    refocus: Option<Refocus>,
}

fn tile_row<'a, T: Tiled>(
    ui: &mut Ui,
    row: TileRow<'a, T, impl AsIdSalt>,
    svc: &Services,
    theme: &Theme,
) -> RowFrame<'a, T> {
    let TileRow { salt, heading_top, items, style } = row;
    let RowStyle { shape, margin, refocus } = style;
    // On a phone the tiles shrink to show that the row scrolls.
    let fit = poster::shelf_fit(ui.ctx(), theme, shape, ui.available_width());
    let look = TileLook { posters: svc.posters(), shape, scale: fit.scale };
    let cell = poster::tile_size(ui, theme, look);
    let tiles = LazyGrid { count: items.len(), cell, gap: vec2(fit.gap, 0.0), margin, refocus };
    let mut pressed = None;
    let mut focused = None;

    scroll::headed(ui, salt, heading_top, |ui| {
        focused = tiles.in_a_row(ui, |ui, index| {
            let item = &items[index];
            if tile::show(ui, svc, theme, item, look) {
                pressed = Some(item);
            }
        });
    });

    RowFrame { pressed, focused }
}

fn cards_of<T: Clone>(items: &[T]) -> Vec<TitleCard>
where
    TitleCard: From<T>,
{
    items.iter().cloned().map(TitleCard::from).collect()
}

/// List shelves open the library tab rather than a copy of it.
fn open_shelf(id: ShelfId, items: impl Into<Vec<TitleCard>>) -> NavAction {
    if let Some(status) = list_status(id) {
        return NavAction::OpenLibrary { list: LibraryList::Status(status) };
    }

    NavAction::OpenCategory { id, items: items.into() }
}

fn list_status(id: ShelfId) -> Option<ListStatus> {
    let ShelfId::Home(row) = id else { return None };

    match row {
        HomeRowId::Watching => Some(ListStatus::Watching),
        HomeRowId::Planned => Some(ListStatus::Planned),
        HomeRowId::RecentlyWatched
        | HomeRowId::NowPlaying
        | HomeRowId::TrendingDay
        | HomeRowId::TrendingWeek
        | HomeRowId::PopularMovies
        | HomeRowId::PopularTv
        | HomeRowId::TopRatedMovies
        | HomeRowId::TopRatedTv => None,
    }
}

pub(crate) fn shelf_heading(ui: &mut Ui, title: &str, theme: &Theme) -> bool {
    let icon = ICON_CHEVRON_RIGHT;
    let title_font = theme.title_font(theme.text_section);
    let icon_font = FontId::new(theme.text_icon_md, icon.font_family());
    let title_galley = ui.painter().layout_no_wrap(title.to_owned(), title_font, theme.title);
    let icon_galley = ui.painter().layout_no_wrap(icon.codepoint.to_owned(), icon_font, theme.muted);

    let width = title_galley.size().x + HEADING_ICON_GAP + icon_galley.size().x;
    let height = title_galley.size().y.max(icon_galley.size().y);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let response = pointing(response);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, title));

    let title_pos = Align2::LEFT_CENTER.anchor_size(rect.left_center(), title_galley.size()).min;
    let icon_pos = Align2::RIGHT_CENTER.anchor_size(rect.right_center(), icon_galley.size()).min;
    ui.painter().galley(title_pos, title_galley, theme.title);
    ui.painter().galley(icon_pos, icon_galley, theme.muted);

    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watching_shelf_opens_library_tab() {
        let action = open_shelf(ShelfId::Home(HomeRowId::Watching), &[]);

        assert_eq!(action, NavAction::OpenLibrary { list: LibraryList::Status(ListStatus::Watching) });
    }

    #[test]
    fn remote_shelf_opens_category_grid() {
        let id = ShelfId::Home(HomeRowId::NowPlaying);

        assert_eq!(open_shelf(id, &[]), NavAction::OpenCategory { id, items: Vec::new() });
    }
}
