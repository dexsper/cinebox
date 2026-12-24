//! A clickable row with a still on its left: a torrent's file, a trailer, a
//! playlist entry.

use egui::{CornerRadius, Frame, Id, Response, Sense, Ui, Vec2, vec2};

use crate::services::images::ImageSlot;
use crate::theme::Theme;
use crate::widgets::button;
use crate::widgets::poster::{self, Fit};

/// Room between the row's edge and its still and text.
pub(crate) const MARGIN: f32 = 12.0;
/// Between the still and the text.
const GAP: f32 = 12.0;
/// Between the text and the progress bar under it.
pub(crate) const PROGRESS_GAP: f32 = 6.0;
const PROGRESS_H: f32 = 3.0;

/// Paints the row and returns its click response; `text` fills the column beside the still.
pub(crate) fn show<'a>(
    ui: &mut Ui,
    theme: &Theme,
    look: Look,
    still: impl FnOnce() -> ImageSlot<'a>,
    text: impl FnOnce(&mut Ui),
) -> Response {
    let mut prepared = Frame::new().corner_radius(theme.rounding(theme.radius_card)).inner_margin(MARGIN).begin(ui);
    prepared.content_ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = GAP;
        poster::fitted_image(row, theme, look.still, look.fit, still);

        row.vertical(|column| {
            column.set_min_width(column.available_width());
            text(column);
        });
    });

    let rect = prepared.allocate_space(ui).rect;
    let response = button::click_rect(ui, look.id, rect);
    let fills = button::RowFills { idle: theme.panel, selected: look.is_selected.then_some(theme.card_selected) };
    prepared.frame.fill = button::row_fill(theme, &response, fills);
    prepared.paint(ui);

    response
}

/// How one row is drawn and whether it is the current one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub id: Id,
    pub still: Vec2,
    pub fit: Fit,
    pub is_selected: bool,
}

/// How much of a file was watched, as a thin bar across the text column.
pub(crate) fn progress(ui: &mut Ui, theme: &Theme, value: f32) {
    ui.add_space(PROGRESS_GAP);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), PROGRESS_H), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), theme.progress_track);

    if value <= 0.0 {
        return;
    }

    let mut fill = rect;
    fill.max.x = rect.left() + rect.width() * value.clamp(0.0, 1.0);
    ui.painter().rect_filled(fill, CornerRadius::same(3), theme.progress_fill);
}
