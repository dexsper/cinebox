//! Chips and the rows they wrap in: tabs, filters, toggles.

use egui::{Response, Ui, Vec2};
use egui_material_icons::icons::ICON_CLOSE;
use rust_i18n::t;

use super::button::{self, Opts};
use super::focus;
use crate::theme::Theme;

/// Between chips in a row.
const GAP: f32 = 6.0;

pub(crate) fn toggle<T: Copy + PartialEq>(selected: &mut Vec<T>, value: T) {
    if let Some(index) = selected.iter().position(|item| *item == value) {
        selected.remove(index);
        return;
    }

    selected.push(value);
}

/// Chips side by side that go on to a new line when they run out of width.
pub(crate) fn row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shown = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(GAP);
        add(ui)
    });

    shown.inner
}

/// A text chip, filled while `active`; `true` when clicked.
pub(crate) fn chip(ui: &mut Ui, theme: &Theme, label: &str, active: bool) -> bool {
    button::label(ui, theme, label, Opts::chip(active))
}

/// A chip with a cross for each of `labels`, what is chosen in `owner`. Returns the position of the one pressed, for
/// the caller to take it out. Then the focus goes to the chip after it, else to the one before it, else to `owner`.
pub(crate) fn removable_row(ui: &mut Ui, theme: &Theme, labels: &[String], owner: &Response) -> Option<usize> {
    if labels.is_empty() {
        return None;
    }

    row(ui, |ui| {
        let mut pressed = None;
        let mut before = None;

        for (index, label) in labels.iter().enumerate() {
            let chip = removable(ui, theme, label);
            let is_last = index + 1 == labels.len();

            if chip.clicked() {
                pressed = Some(index);
                focus::reveal_again(ui.ctx());

                // The ids go by position: a chip that comes after the pressed one gets its id, and the focus with it.
                if is_last && chip.has_focus() {
                    before.as_ref().unwrap_or(owner).request_focus();
                }
            }

            before = Some(chip);
        }

        pressed
    })
}

fn removable(ui: &mut Ui, theme: &Theme, label: &str) -> Response {
    let pad_y = button::icon_label_pad_y(ui, theme, ICON_CLOSE, button::CHIP_H);
    let opts = Opts::chip(true).pad_y(pad_y);

    button::icon_label_response(ui, theme, ICON_CLOSE, label, opts)
}

/// One chip per option, the current one filled; `true` when the choice changed.
pub(crate) fn single_row<T: Copy + PartialEq, L: AsRef<str>>(
    ui: &mut Ui,
    theme: &Theme,
    value: &mut T,
    options: &[T],
    label: impl Fn(T) -> L,
) -> bool {
    row(ui, |ui| {
        let mut changed = false;
        for option in options {
            let is_on = *value == *option;
            if chip(ui, theme, label(*option).as_ref(), is_on) && !is_on {
                *value = *option;
                changed = true;
            }
        }

        changed
    })
}

/// "Any" and a toggle per option; none selected means any.
pub(crate) fn multi_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    selected: &mut Vec<T>,
    options: &[T],
    label: impl Fn(T) -> String,
) -> bool {
    row(ui, |ui| {
        let mut changed = false;
        let any_on = selected.is_empty();
        let any_clicked = chip(ui, theme, t!("filter.any").as_ref(), any_on);

        if any_clicked && !any_on {
            selected.clear();
            changed = true;
        }

        for opt in options {
            let active = selected.contains(opt);
            if !chip(ui, theme, &label(*opt), active) {
                continue;
            }

            toggle(selected, *opt);
            changed = true;
        }

        changed
    })
}
