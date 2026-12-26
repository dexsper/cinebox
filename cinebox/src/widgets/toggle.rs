//! A switch, and the row that turns it with its caption.

use egui::{Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};

use crate::theme::Theme;
use crate::widgets::button;

pub(crate) const SIZE: Vec2 = vec2(44.0, 26.0);
/// Between the switch and what is beside it.
pub(crate) const GAP: f32 = 12.0;
/// Between a caption and its hint.
pub(crate) const HINT_GAP: f32 = 3.0;
const ROW_PAD_Y: f32 = 4.0;

/// `true` when the user turned it.
pub(crate) fn row(ui: &mut Ui, theme: &Theme, label: &str, hint: Option<&str>, value: &mut bool) -> bool {
    let row_w = ui.available_width();
    let text_w = (row_w - SIZE.x - GAP).max(1.0);

    let label_font = theme.ui_font(theme.text_label);
    let label_galley = ui.painter().layout(label.to_owned(), label_font, theme.label, text_w);

    let label_h = label_galley.size().y;
    let hint_galley = hint.map(|hint| {
        let font = theme.ui_font(theme.text_caption);
        ui.painter().layout(hint.to_owned(), font, theme.muted, text_w)
    });

    let hint_h = hint_galley.as_ref().map(|galley| galley.size().y);
    let text_h = text_height(label_h, hint_h);
    let inner_h = inner_height(text_h);
    let height = row_height(text_h);
    let (rect, _) = ui.allocate_exact_size(vec2(row_w, height), Sense::hover());
    let text_top = rect.top() + ROW_PAD_Y + (inner_h - text_h) * 0.5;

    ui.painter().galley(pos2(rect.left(), text_top), label_galley, theme.label);

    if let Some(hint_galley) = hint_galley {
        let hint_y = text_top + label_h + HINT_GAP;
        ui.painter().galley(pos2(rect.left(), hint_y), hint_galley, theme.muted);
    }

    let switch_top = rect.top() + ROW_PAD_Y + (inner_h - SIZE.y) * 0.5;
    let switch_rect = Rect::from_min_size(pos2(rect.right() - SIZE.x, switch_top), SIZE);

    let mut knob = ui.new_child(UiBuilder::new().max_rect(switch_rect));
    paint(&mut knob, theme, *value);

    if !button::click_rect(ui, ui.id().with(label), rect).clicked() {
        return false;
    }

    *value = !*value;
    true
}

fn text_height(label_h: f32, hint_h: Option<f32>) -> f32 {
    let Some(hint_h) = hint_h else {
        return label_h;
    };

    label_h + HINT_GAP + hint_h
}

fn inner_height(text_h: f32) -> f32 {
    text_h.max(SIZE.y)
}

fn row_height(text_h: f32) -> f32 {
    inner_height(text_h) + ROW_PAD_Y * 2.0
}

/// The switch alone; the caller makes it react.
pub(crate) fn paint(ui: &mut Ui, theme: &Theme, on: bool) {
    let (rect, _) = ui.allocate_exact_size(SIZE, Sense::hover());
    let radius = theme.rounding(SIZE.y / 2.0);

    let fill = if on { theme.btn_primary_bg } else { theme.toggle_off };

    ui.painter().rect_filled(rect, radius, fill);

    let pad = 3.0;
    let knob_r = (SIZE.y - pad * 2.0) / 2.0;
    let knob_x = if on { rect.right() - pad - knob_r } else { rect.left() + pad + knob_r };

    let knob = if on { theme.btn_primary_fg } else { theme.title };

    let knob_pos = pos2(knob_x, rect.center().y);
    ui.painter().circle_filled(knob_pos, knob_r, knob);
}
