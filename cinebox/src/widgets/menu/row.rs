//! How a row of the menu looks, on the side rail and on a phone.

use egui::{Align2, Color32, Pos2, Rect, Response, Ui, WidgetInfo, WidgetType, pos2, vec2};
use egui_material_icons::icons::{ICON_EXPAND_LESS, ICON_EXPAND_MORE};

use super::Row;
use crate::theme::Theme;
use crate::widgets::focus;
use crate::widgets::icon::{self, Icon};
use crate::widgets::poster::{self, Wrap};

/// Thickness of the bar that marks the active item.
pub(crate) const ACCENT_W: f32 = 3.0;
pub(crate) const ACCENT_LEN: f32 = 22.0;
/// Icon center and label start inside a row.
const ICON_X: f32 = 22.0;
const LABEL_X: f32 = 52.0;
/// How far the rows of a group stand in from its header.
const NESTED_INDENT: f32 = 16.0;
/// Between a label that is cut short and the end of the row.
const LABEL_END: f32 = 8.0;
/// The same in a header, with room for its arrow.
const HEADER_LABEL_END: f32 = 32.0;
/// Center of a header's arrow, from the end of the row.
const ARROW_X: f32 = 18.0;

/// How a row is shown this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    pub is_active: bool,

    /// Of the group, for its header.
    pub is_open: bool,

    /// How far the labels are shown, from 0 (icons only) to 1.
    pub reveal: f32,

    /// The width of the row once its label is shown in full.
    pub full_w: f32,
}

/// The fill of a menu item: lit under the focus mark, raised while it is the current page.
pub(crate) fn item_fill(response: &Response, is_active: bool, theme: &Theme) -> Color32 {
    if focus::own_mark(response) {
        return theme.widget_hover;
    }

    if is_active { theme.widget_active } else { Color32::TRANSPARENT }
}

/// Paints `row` where `response` is.
pub(crate) fn paint(ui: &Ui, theme: &Theme, response: &Response, row: &Row, look: Look) {
    let Look { is_active, is_open, reveal, full_w } = look;
    let rect = response.rect;
    let title = row.title();
    response.widget_info(|| describe(row, look, &title));

    let fill = item_fill(response, is_active, theme);

    // Scrolled out of view, the row is still there for the D-pad.
    if !ui.is_rect_visible(rect) {
        return;
    }

    let painter = ui.painter();
    painter.rect_filled(rect, theme.rounding(theme.radius_card), fill);

    if is_active {
        let accent_top = rect.center().y - ACCENT_LEN * 0.5;
        let accent = Rect::from_min_size(pos2(rect.left(), accent_top), vec2(ACCENT_W, ACCENT_LEN));
        painter.rect_filled(accent, theme.rounding(ACCENT_W), theme.title);
    }

    let foreground = if is_active { theme.title } else { theme.muted_bright };
    let full_indent = if row.is_nested() { NESTED_INDENT } else { 0.0 };
    let left = rect.left() + full_indent * reveal;
    let middle = rect.center().y;
    paint_icon(ui, pos2(left + ICON_X, middle), row.icon(), theme.text_icon_lg, foreground);

    if reveal <= 0.0 {
        return;
    }

    let color = foreground.gamma_multiply(reveal);
    let end = if row.is_header() { HEADER_LABEL_END } else { LABEL_END };
    let label_w = full_w - full_indent - LABEL_X - end;
    let wrap = Wrap { color, font_size: theme.text_label, width: label_w, max_rows: 1 };
    let label = poster::wrap_lines(ui, theme, &title, wrap);
    let label_rect = Align2::LEFT_CENTER.anchor_size(pos2(left + LABEL_X, middle), label.size());
    painter.with_clip_rect(rect.intersect(ui.clip_rect())).galley(label_rect.min, label, color);

    if row.is_header() {
        let arrow = if is_open { ICON_EXPAND_LESS } else { ICON_EXPAND_MORE };
        paint_icon(ui, pos2(rect.right() - ARROW_X, middle), Icon::Known(arrow), theme.text_icon_md, color);
    }
}

fn describe(row: &Row, look: Look, title: &str) -> WidgetInfo {
    if row.is_header() {
        return WidgetInfo::selected(WidgetType::CollapsingHeader, true, look.is_open, title);
    }

    WidgetInfo::selected(WidgetType::Button, true, look.is_active, title)
}

fn paint_icon(ui: &Ui, center: Pos2, icon: Icon<'_>, size: f32, color: Color32) {
    let glyph = icon::layout(ui, icon, size, color);
    let rect = Align2::CENTER_CENTER.anchor_size(center, glyph.size());

    ui.painter().galley(rect.min, glyph, color);
}
