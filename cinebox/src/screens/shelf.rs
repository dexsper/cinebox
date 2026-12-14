//! Horizontal poster shelf with a clickable heading, shared by Home and section hubs.

use cinebox_core::{CatalogItem, HomeRowId, LibraryList, ListStatus};
use cinebox_tmdb::ShelfId;
use egui::{Align2, FontId, RichText, Sense, Ui, WidgetInfo, WidgetType, vec2};
use egui_material_icons::icons::ICON_CHEVRON_RIGHT;
use rust_i18n::t;

use crate::app::nav::NavAction;
use crate::services::Services;
use crate::theme::Theme;
use crate::widgets::button::pointing;
use crate::widgets::poster::{self, TileLook};
use crate::widgets::scroll;

const HEADING_ICON_GAP: f32 = 4.0;

/// A row of posters under a heading.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shelf<'a> {
    pub id: ShelfId,
    pub items: &'a [CatalogItem],
    /// Why the row could not be loaded, shown next to whatever items it still has.
    pub error: Option<&'a str>,
}

pub(crate) fn shelf(ui: &mut Ui, shelf: &Shelf<'_>, svc: &Services, theme: &Theme) -> Option<NavAction> {
    let &Shelf { id, items, error } = shelf;
    let heading_top = ui.cursor().top();
    ui.add_space(12.0);

    let is_heading_clicked = shelf_heading(ui, crate::i18n::shelf_title(id).as_ref(), theme);
    let heading_action = is_heading_clicked.then(|| open_shelf(id, items));

    if let Some(error) = error {
        let text = RichText::new(t!("catalog.shelf_failed")).size(theme.text_small);
        ui.label(text.color(theme.err)).on_hover_text(error);
    }

    if items.is_empty() {
        if error.is_none() {
            ui.label(RichText::new(t!("catalog.empty").as_ref()).size(theme.text_small).color(theme.muted));
        }

        return heading_action;
    }

    let tile_action = tile_row(ui, shelf, heading_top, svc, theme);
    heading_action.or(tile_action)
}

fn tile_row(ui: &mut Ui, shelf: &Shelf<'_>, heading_top: f32, svc: &Services, theme: &Theme) -> Option<NavAction> {
    let &Shelf { id, items, .. } = shelf;
    let fit = poster::shelf_fit(ui.ctx(), theme, ui.available_width());
    let posters = svc.posters();
    let mut action = None;

    scroll::headed(ui, ("shelf", id.as_key()), heading_top, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = fit.gap;

            for item in items {
                let look = TileLook { marks: svc.tile_marks(item.kind, item.id), scale: fit.scale };
                if let Some(nav) = poster::catalog_tile(ui, theme, item, posters, look) {
                    action = Some(nav);
                }
            }
        });
    });

    action
}

/// List shelves open the library tab rather than a copy of it.
fn open_shelf(id: ShelfId, items: &[CatalogItem]) -> NavAction {
    if let Some(status) = list_status(id) {
        return NavAction::OpenLibrary { list: LibraryList::Status(status) };
    }

    NavAction::OpenCategory { id, items: items.to_vec() }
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
