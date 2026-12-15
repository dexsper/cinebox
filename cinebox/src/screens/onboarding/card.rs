//! The wizard's centered card over a dimmed window, and its selectable rows.

use egui::{
    Align2, Area, Context, FontId, Frame, Id, Margin, Order, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder,
    WidgetInfo, WidgetType, pos2, vec2,
};

use crate::platform;
use crate::theme::Theme;
use crate::widgets::{button, focus};

const CARD_W: f32 = 560.0;
const WINDOW_GAP: f32 = 24.0;
const SLIDE: f32 = 12.0;
const CHOICE_H: f32 = 44.0;
const CHOICE_WITH_NOTE_H: f32 = 56.0;
const CHOICE_PAD_X: f32 = 14.0;
/// On a phone: the card keeps this far from the screen's safe edges.
const COMPACT_GAP: f32 = 8.0;
const COMPACT_MARGIN: i8 = 16;
const MARGIN: i8 = 28;

/// Paint `add` in a card centered below the title bar, dimming and blocking
/// everything else. `t` (0..=1) drives the fade and slide-in.
pub(super) fn show(ctx: &Context, theme: &Theme, t: f32, add: impl FnOnce(&mut Ui)) {
    let body = body_rect(ctx, theme);
    let is_compact = platform::compact(ctx).is_some();
    // The dim covers the screen; the card keeps above the keyboard, on a phone to the safe part.
    let room = if is_compact { compact_room(ctx, body) } else { above_keyboard(ctx, body) };
    let height_id = Id::new("cinebox-onboarding-card-h");
    let remembered = ctx.data(|d| d.get_temp::<f32>(height_id));
    let last_h = remembered.unwrap_or(room.height());

    Area::new(Id::new("cinebox-onboarding")).order(Order::Foreground).fixed_pos(body.min).constrain(false).show(
        ctx,
        |ui| {
            ui.set_min_size(body.size());
            ui.set_clip_rect(body);
            ui.painter().rect_filled(body, 0.0, theme.overlay_at(t));
            ui.interact(body, Id::new("cinebox-onboarding-block"), Sense::CLICK);
            focus::trap(ui);

            let gap = if is_compact { COMPACT_GAP } else { WINDOW_GAP };
            let card = card_rect(room, last_h, t, gap);
            let builder = UiBuilder::new().max_rect(card);
            let scope = ui.scope_builder(builder, |ui| card_frame(ui, theme, is_compact, add));

            let measured = scope.response.rect.height();
            ctx.data_mut(|d| d.insert_temp(height_id, measured));
        },
    );
}

/// Height the card body may scroll within, leaving room for header and footer.
#[must_use]
pub(super) fn max_body_height(ctx: &Context, theme: &Theme, chrome_h: f32) -> f32 {
    let room = above_keyboard(ctx, body_rect(ctx, theme));
    (room.height() - WINDOW_GAP * 2.0 - chrome_h).max(160.0)
}

fn body_rect(ctx: &Context, theme: &Theme) -> Rect {
    let full = ctx.content_rect();
    // The desktop title bar stays usable for moving and closing the window.
    if !platform::profile(ctx).is_desktop_window() {
        return full;
    }

    let top = full.top() + theme.title_bar_h;
    Rect::from_min_max(pos2(full.left(), top), full.right_bottom())
}

fn card_rect(body: Rect, height: f32, t: f32, gap: f32) -> Rect {
    let width = CARD_W.min(body.width() - gap * 2.0);
    let height = height.min(body.height() - gap * 2.0);
    let slide = (1.0 - t) * SLIDE;

    let left = body.center().x - width / 2.0;
    let top = body.center().y - height / 2.0 + slide;
    let bottom = body.bottom() - gap;

    Rect::from_min_max(pos2(left, top), pos2(left + width, bottom))
}

fn card_frame(ui: &mut Ui, theme: &Theme, is_compact: bool, add: impl FnOnce(&mut Ui)) {
    let radius = theme.rounding(theme.radius_dialog);
    let margin = if is_compact { COMPACT_MARGIN } else { MARGIN };
    let frame = Frame::new()
        .fill(theme.panel_elevated)
        .stroke(Stroke::new(1.0, theme.window_edge))
        .corner_radius(radius)
        .inner_margin(Margin::same(margin));

    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !is_compact {
            add(ui);
            return;
        }

        // A phone on its side is shorter than most steps: the whole card scrolls.
        let max_h = ui.available_height();
        ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, add);
    });
}

/// On a TV the keyboard rises over the window's bottom, and the card keeps above it.
fn above_keyboard(ctx: &Context, body: Rect) -> Rect {
    let bottom = body.bottom() - platform::keyboard_inset(ctx);

    Rect::from_min_max(body.min, pos2(body.right(), bottom.max(body.top())))
}

/// On a phone the card keeps clear of the system bars, the cutout and the keyboard.
fn compact_room(ctx: &Context, full: Rect) -> Rect {
    let edge = platform::edge_inset(ctx);
    let bottom = platform::keyboard_inset(ctx).max(edge.bottomf());
    let min = pos2(full.left() + edge.leftf(), full.top() + edge.topf());
    let max = pos2(full.right() - edge.rightf(), full.bottom() - bottom);

    Rect::from_min_max(min, max)
}

/// On a phone the card itself scrolls, so the step body needs no scroll of its own.
#[must_use]
pub(super) fn scrolls_whole(ctx: &Context) -> bool {
    platform::compact(ctx).is_some()
}

/// A full-width selectable row: a title and an optional muted note under it.
pub(super) fn choice(ui: &mut Ui, theme: &Theme, title: &str, note: Option<&str>, selected: bool) -> bool {
    let size = vec2(ui.available_width(), choice_height(note));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = button::pointing(response);
    if selected {
        focus::prefer(&response);
    }

    let enabled = response.enabled();
    let kind = WidgetType::SelectableLabel;
    response.widget_info(|| WidgetInfo::selected(kind, enabled, selected, title));

    let fill = choice_fill(theme, selected, focus::lit(&response));
    let stroke = choice_stroke(theme, selected);
    let radius = theme.rounding(theme.radius_card);
    let painter = ui.painter();
    painter.rect(rect, radius, fill, stroke, egui::StrokeKind::Inside);

    let left = rect.left() + CHOICE_PAD_X;
    let Some(note) = note else {
        let font = FontId::proportional(theme.text_body);
        let at = pos2(left, rect.center().y);
        painter.text(at, Align2::LEFT_CENTER, title, font, theme.title);
        return response.clicked();
    };

    let title_font = FontId::proportional(theme.text_body);
    let note_font = FontId::proportional(theme.text_small);

    let upper = pos2(left, rect.center().y - 1.0);
    let lower = pos2(left, rect.center().y + 1.0);

    let (title_color, note_color) = (theme.title, theme.muted);
    painter.text(upper, Align2::LEFT_BOTTOM, title, title_font, title_color);
    painter.text(lower, Align2::LEFT_TOP, note, note_font, note_color);

    response.clicked()
}

fn choice_height(note: Option<&str>) -> f32 {
    if note.is_some() {
        return CHOICE_WITH_NOTE_H;
    }

    CHOICE_H
}

fn choice_fill(theme: &Theme, selected: bool, hovered: bool) -> egui::Color32 {
    if selected {
        return theme.card_selected;
    }

    if hovered {
        return theme.widget_hover;
    }

    theme.input_bg
}

fn choice_stroke(theme: &Theme, selected: bool) -> Stroke {
    if selected {
        return Stroke::new(1.5, theme.btn_primary_bg);
    }

    Stroke::new(1.0, theme.window_edge)
}
