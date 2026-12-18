//! Rows shared by the player's flyouts and sheets.

use egui::{Color32, FontId, Rect, Response, Sense, Ui, pos2, vec2};
use egui_material_icons::icons::ICON_CHECK;

use crate::platform;
use crate::theme::Theme;
use crate::widgets::button;
use crate::widgets::focus;
use crate::widgets::poster::{self, Wrap};

const ROW_H: f32 = 36.0;
/// In hand: rows a finger hits.
const TOUCH_ROW_H: f32 = 48.0;
pub(super) const ROW_GAP: f32 = 8.0;
/// Between the row's edges and its content.
pub(super) const ROW_PAD: egui::Vec2 = egui::Vec2::new(10.0, 4.0);

/// A choice of a list, the picked one checked.
#[derive(Debug, Clone, Copy)]
pub(super) struct Choice<'a> {
    pub label: &'a str,
    /// A muted line under the label.
    pub note: Option<&'a str>,
    pub is_selected: bool,
}

/// Taller in hand, where a finger picks the row.
pub(super) fn height(ui: &Ui) -> f32 {
    if platform::profile(ui.ctx()).is_handheld() { TOUCH_ROW_H } else { ROW_H }
}

/// The row's fill under the pointer and the D-pad, the selected one keeping its own.
pub(super) fn paint_fill(ui: &Ui, theme: &Theme, rect: Rect, response: &Response, selected: Option<Color32>) {
    let fill = button::row_fill(theme, response, button::RowFills { idle: Color32::TRANSPARENT, selected });
    if fill == Color32::TRANSPARENT {
        return;
    }

    ui.painter().rect_filled(rect, theme.rounding(theme.radius_card), fill);
}

/// A clickable row as wide as the list.
pub(super) fn hover(ui: &mut Ui, id_salt: &str, height: f32) -> (Rect, Response) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let response = button::click_rect(ui, ui.id().with(id_salt), rect);

    (rect, response)
}

/// The top of content `height` tall centered in `rect`.
pub(super) fn galley_y(rect: Rect, height: f32) -> f32 {
    rect.center().y - height * 0.5
}

/// `true` when clicked.
pub(super) fn choice(ui: &mut Ui, theme: &Theme, choice: &Choice<'_>) -> bool {
    let Choice { label, note, is_selected } = *choice;
    let note_font = theme.ui_font(theme.text_small);
    let note_h = note.map_or(0.0, |note| ui.painter().layout_no_wrap(note.to_owned(), note_font, theme.muted).size().y);
    let row_h = height(ui) + note_h;

    let (rect, mut response) = hover(ui, label, row_h);
    if is_selected {
        focus::prefer(&response);
    }

    paint_fill(ui, theme, rect, &response, is_selected.then_some(theme.card_selected));

    let inner = rect.shrink2(ROW_PAD);

    let check = ICON_CHECK;
    let check_font = FontId::new(theme.text_icon, check.font_family());
    let check_galley = ui.painter().layout_no_wrap(check.codepoint.to_owned(), check_font, theme.title);
    let trailing = if is_selected { check_galley.size().x + ROW_GAP } else { 0.0 };
    let text_w = (inner.width() - trailing).max(1.0);

    let label_font = theme.ui_font(theme.text_body);
    let label_desired = ui.painter().layout_no_wrap(label.to_owned(), label_font, theme.label).size().x;
    if label_desired > text_w + 0.5 {
        response = response.on_hover_text(label);
    }

    let label_wrap = Wrap { color: theme.label, font_size: theme.text_body, width: text_w, max_rows: 1 };
    let label_galley = poster::wrap_lines(ui, theme, label, label_wrap);
    let label_h = label_galley.size().y;
    let label_y = galley_y(inner, label_h + note_h);
    ui.painter().galley(pos2(inner.left(), label_y), label_galley, theme.label);

    if let Some(note) = note {
        let note_wrap = Wrap { color: theme.muted, font_size: theme.text_small, width: text_w, max_rows: 1 };
        let note_galley = poster::wrap_lines(ui, theme, note, note_wrap);
        ui.painter().galley(pos2(inner.left(), label_y + label_h), note_galley, theme.muted);
    }

    if is_selected {
        let check_pos = pos2(inner.right() - check_galley.size().x, galley_y(inner, check_galley.size().y));
        ui.painter().galley(check_pos, check_galley, theme.title);
    }

    response.clicked()
}
