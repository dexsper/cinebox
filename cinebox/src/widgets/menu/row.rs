//! How a row of the menu looks, on the side rail and on a phone.

use egui::{Align2, Color32, Pos2, Rect, Response, Ui, WidgetInfo, WidgetType, pos2, vec2};
use egui_material_icons::MaterialIcon;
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

/// A button that stands in line with the rows, though it leads to no entry of the menu.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Button<'a> {
    pub icon: MaterialIcon,

    pub title: &'a str,
}

/// What [`paint_item`] draws on a line of the menu.
struct Face<'a> {
    icon: Icon<'a>,

    title: &'a str,

    /// How far it stands in once its label is shown in full.
    indent: f32,

    /// At the end of the line.
    arrow: Option<MaterialIcon>,

    fill: Color32,

    foreground: Color32,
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
    let title = row.title();
    response.widget_info(|| describe(row, look, &title));

    let arrow = if look.is_open { ICON_EXPAND_LESS } else { ICON_EXPAND_MORE };
    let face = Face {
        icon: row.icon(),
        title: &title,
        indent: if row.is_nested() { NESTED_INDENT } else { 0.0 },
        arrow: row.is_header().then_some(arrow),
        fill: item_fill(response, look.is_active, theme),
        foreground: foreground(theme, look),
    };

    paint_item(ui, theme, response, &face, look);
}

/// Paints `button` where `response` is. One that takes no clicks is faded and never lights up.
pub(crate) fn paint_button(ui: &Ui, theme: &Theme, response: &Response, button: Button<'_>, look: Look) {
    let Button { icon, title } = button;
    let is_enabled = response.sense.senses_click();
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, is_enabled, look.is_active, title));

    let icon = Icon::Known(icon);
    let color = foreground(theme, look);
    let (fill, foreground) = if is_enabled {
        (item_fill(response, look.is_active, theme), color)
    } else {
        (Color32::TRANSPARENT, color.gamma_multiply(ui.visuals().disabled_alpha()))
    };

    let face = Face { icon, title, indent: 0.0, arrow: None, fill, foreground };
    paint_item(ui, theme, response, &face, look);
}

fn foreground(theme: &Theme, look: Look) -> Color32 {
    if look.is_active { theme.title } else { theme.muted_bright }
}

fn paint_item(ui: &Ui, theme: &Theme, response: &Response, face: &Face<'_>, look: Look) {
    let &Face { icon, title, indent, arrow, fill, foreground } = face;
    let Look { is_active, reveal, full_w, .. } = look;
    let rect = response.rect;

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

    let left = rect.left() + indent * reveal;
    let middle = rect.center().y;
    paint_icon(ui, pos2(left + ICON_X, middle), icon, theme.text_icon_lg, foreground);

    if reveal <= 0.0 {
        return;
    }

    let color = foreground.gamma_multiply(reveal);
    let end = if arrow.is_some() { HEADER_LABEL_END } else { LABEL_END };
    let label_w = full_w - indent - LABEL_X - end;
    let wrap = Wrap { color, font_size: theme.text_label, width: label_w, max_rows: 1 };
    let label = poster::wrap_lines(ui, theme, title, wrap);
    let label_rect = Align2::LEFT_CENTER.anchor_size(pos2(left + LABEL_X, middle), label.size());
    painter.with_clip_rect(rect.intersect(ui.clip_rect())).galley(label_rect.min, label, color);

    if let Some(arrow) = arrow {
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
