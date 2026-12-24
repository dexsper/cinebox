//! `ComboBox` chrome shared by settings and torrent filters.

use egui::style::StyleModifier;
use egui::{Color32, ComboBox, CursorIcon, Margin, Popup, Response, RichText, TextStyle, Ui, vec2};

use super::button::{self, PAD_X, PAD_Y};

use crate::platform;
use crate::theme::Theme;
use crate::widgets::flyout;
use crate::widgets::focus;
use crate::widgets::scroll;

pub(crate) const HEIGHT: f32 = button::CONTROL_H;
/// The open list keeps this far from the screen's edges.
const SCREEN_GAP: f32 = 8.0;

/// What a dropdown offers and how each option reads.
pub(crate) struct Choices<'a, T, L> {
    pub options: &'a [T],
    pub label: L,
}

/// The closed box: its state's id and its height.
#[derive(Clone, Copy)]
pub(crate) struct Closed<'a> {
    pub id: &'a str,
    pub height: f32,
}

pub(crate) fn apply_visuals(ui: &mut Ui, theme: &Theme) {
    apply_sized_visuals(ui, theme, HEIGHT);
}

/// [`apply_visuals`] for a closed box `height` tall.
fn apply_sized_visuals(ui: &mut Ui, theme: &Theme, height: f32) {
    ui.spacing_mut().interact_size.y = height;
    ui.spacing_mut().button_padding = vec2(PAD_X, pad_y(ui, height));
    ui.style_mut().interaction.selectable_labels = false;

    let radius = theme.rounding(theme.radius_card);
    let stroke = theme.edge();
    let widgets = &mut ui.visuals_mut().widgets;

    widgets.inactive.weak_bg_fill = theme.input_bg;
    widgets.inactive.bg_fill = theme.input_bg;
    widgets.inactive.bg_stroke = stroke;
    widgets.inactive.corner_radius = radius;
    widgets.inactive.expansion = 0.0;
    widgets.hovered.weak_bg_fill = theme.widget_hover;
    widgets.hovered.bg_fill = theme.widget_hover;
    widgets.hovered.bg_stroke = stroke;
    widgets.hovered.corner_radius = radius;
    widgets.hovered.expansion = 0.0;
    widgets.active.weak_bg_fill = theme.widget_active;
    widgets.active.bg_fill = theme.widget_active;
    widgets.active.corner_radius = radius;
    widgets.active.expansion = 0.0;
    widgets.open.weak_bg_fill = theme.input_bg;
    widgets.open.bg_stroke = stroke;
    widgets.open.corner_radius = radius;
}

/// Vertical padding that keeps the closed combo exactly `height` tall:
/// `max(text row, arrow icon) + 2 * PAD_Y` would overshoot [`HEIGHT`]. A taller
/// box splits its extra height between both pads, since egui adds the rest
/// below the text.
fn pad_y(ui: &Ui, height: f32) -> f32 {
    let text_font = TextStyle::Button.resolve(ui.style());
    let text_h = ui.ctx().fonts_mut(|f| f.row_height(&text_font));
    let content_h = text_h.max(ui.spacing().icon_width);
    let max_pad = PAD_Y + (height - HEIGHT) / 2.0;

    ((height - content_h) / 2.0).clamp(0.0, max_pad)
}

/// The closed combo's width for the longest of `labels`, so it fits every choice and keeps its size on a new one.
#[must_use]
pub(crate) fn fit_width(ui: &Ui, labels: impl IntoIterator<Item = String>) -> f32 {
    let font = TextStyle::Button.resolve(ui.style());
    let mut widest = 0.0_f32;
    for label in labels {
        let galley = ui.painter().layout_no_wrap(label, font.clone(), Color32::WHITE);
        widest = widest.max(galley.size().x);
    }

    let spacing = ui.spacing();
    let arrow = spacing.icon_spacing + spacing.icon_width;

    widest + arrow + (2.0 * PAD_X)
}

pub(crate) fn popup_style(theme: &Theme) -> StyleModifier {
    let fill = theme.panel_elevated;
    let hover = theme.widget_hover;

    StyleModifier::new(move |style| {
        style.visuals.window_fill = fill;
        style.visuals.panel_fill = fill;
        style.visuals.extreme_bg_color = fill;
        style.visuals.faint_bg_color = fill;
        style.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        style.visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
        style.visuals.widgets.hovered.weak_bg_fill = hover;
        style.visuals.widgets.hovered.bg_fill = hover;
        style.interaction.selectable_labels = false;
        style.visuals.interact_cursor = Some(CursorIcon::PointingHand);
        style.spacing.item_spacing.y = 4.0;
        style.spacing.button_padding = vec2(PAD_X, PAD_Y);
        style.spacing.menu_margin = Margin::same(flyout::PAD);
    })
}

/// On a phone the options are tap-sized and the list fits the screen above
/// or below the box, scrolling when there are more; elsewhere as styled.
pub(crate) fn fit_popup(ui: &Ui, theme: &Theme, combo: ComboBox) -> ComboBox {
    let ctx = ui.ctx();
    if platform::compact(ctx).is_none() {
        return combo.popup_style(popup_style(theme));
    }

    let edge = platform::edge_inset(ctx);
    let covered = platform::keyboard_inset(ctx).max(edge.bottomf());
    let usable_h = ctx.content_rect().height() - edge.topf() - covered;
    let menu_margin = f32::from(flyout::PAD) * 2.0;
    let room = (usable_h - HEIGHT) / 2.0 - menu_margin - SCREEN_GAP;
    let height = ui.spacing().combo_height.min(room).max(button::TOUCH_H);

    let base = popup_style(theme);
    let style = StyleModifier::new(move |style| {
        base.apply(style);
        style.spacing.interact_size.y = button::TOUCH_H;
    });

    combo.popup_style(style).height(height)
}

pub(crate) fn show<T: Copy + PartialEq + std::fmt::Display>(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    value: &mut T,
    options: &[T],
) -> bool {
    show_with(ui, theme, id, value, Choices { options, label: |opt: T| opt.to_string() })
}

pub(crate) fn show_with<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    value: &mut T,
    choices: Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    show_sized(ui, theme, Closed { id, height: HEIGHT }, value, choices).changed()
}

/// [`show_with`] for a closed box of another height, as beside tap-sized buttons. Returns the box, which has
/// `changed` when another option was chosen.
pub(crate) fn show_sized<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    closed: Closed<'_>,
    value: &mut T,
    choices: Choices<'_, T, impl Fn(T) -> String>,
) -> Response {
    let Closed { id, height } = closed;
    let Choices { options, label } = choices;
    let width = ui.available_width();
    let selected = RichText::new(label(*value)).color(theme.label);

    let shown = ui.scope(|ui| {
        apply_sized_visuals(ui, theme, height);
        let unstyled = ComboBox::from_id_salt(id).width(width).selected_text(selected);
        let combo = fit_popup(ui, theme, unstyled).show_ui(ui, |ui| {
            let ctx = ui.ctx().clone();

            scroll::afloat(&ctx, || open_list(ui, value, options, &label))
        });
        let mut response = button::pointing(combo.response);

        if combo.inner == Some(true) {
            response.mark_changed();
        }

        response
    });

    shown.inner
}

/// For a box that scrolls with its page: once it is out of view, its open list closes instead of hanging over what has
/// come into its place.
pub(crate) fn close_out_of_view(ui: &Ui, closed: &Response) {
    let popup = Popup::default_response_id(closed);
    let ctx = ui.ctx();

    if ui.is_rect_visible(closed.rect) || !Popup::is_id_open(ctx, popup) {
        return;
    }

    Popup::close_id(ctx, popup);
    ctx.request_repaint();
}

fn open_list<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, options: &[T], label: &impl Fn(T) -> String) -> bool {
    let mut changed = false;
    focus::trap(ui);
    let opening = focus::focused_layer(ui.ctx()) != Some(ui.layer_id());

    for opt in options {
        let current = *value == *opt;
        let clicked = ui.selectable_value(value, *opt, label(*opt));
        focus::track(&clicked);

        if opening && current {
            focus::enter_popup(&clicked);
        }

        changed |= clicked.changed();
    }

    changed
}
