//! `ComboBox` that keeps several values checked.

use egui::{Align2, Atom, Button, ComboBox, FontId, Id, PopupCloseBehavior, Response, RichText, Ui, vec2};
use egui_material_icons::icons::ICON_CHECK;
use rust_i18n::t;

use super::button;
use super::chips;
use super::combo;
use crate::theme::Theme;
use crate::widgets::focus;

/// The box, and under it a chip for each value that is chosen, to take it out.
pub(crate) fn show_with<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    id: &str,
    selected: &mut Vec<T>,
    choices: combo::Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    let combo::Choices { options, label } = choices;
    let mut changed = false;
    let width = ui.available_width();
    let text = closed_label(selected, &label);
    let selected_text = RichText::new(text).color(theme.label);

    let shown = ui.scope(|ui| {
        combo::apply_visuals(ui, theme);
        // Several values: picking one keeps the list open for the next.
        let closing = PopupCloseBehavior::CloseOnClickOutside;
        let closed = ComboBox::from_id_salt(id).width(width).selected_text(selected_text).close_behavior(closing);
        let combo = combo::fit_popup(ui, theme, closed).show_ui(ui, |ui| {
            focus::trap(ui);
            let opening = focus::focused_layer(ui.ctx()) != Some(ui.layer_id());
            let first_on = options.iter().position(|opt| selected.contains(opt));
            let entry = first_on.unwrap_or(0);
            for (index, opt) in options.iter().enumerate() {
                let on = selected.contains(opt);
                let row = option_row(ui, theme, &label(*opt), on);
                focus::track(&row);
                if opening && index == entry {
                    focus::enter_popup(&row);
                }

                if !row.clicked() {
                    continue;
                }

                chips::toggle(selected, *opt);
                changed = true;
            }
        });
        button::pointing(combo.response)
    });

    let labels: Vec<String> = selected.iter().map(|value| label(*value)).collect();
    if let Some(index) = chips::removable_row(ui, theme, &labels, &shown.inner) {
        selected.remove(index);
        changed = true;
    }

    changed
}

/// A line of the open list, with room for the check mark whether it has one or not.
fn option_row(ui: &mut Ui, theme: &Theme, label: &str, is_on: bool) -> Response {
    let mark = Id::new("multiselect-check");
    // Without a height the mark, which is taller than the text, does not make the line taller.
    let atoms = (label, Atom::grow(), Atom::custom(mark, vec2(theme.text_icon, 0.0)));
    let row = Button::selectable(is_on, atoms).atom_ui(ui);

    if let Some(place) = row.rect(mark).filter(|_| is_on) {
        let font = FontId::new(theme.text_icon, ICON_CHECK.font_family());
        ui.painter().text(place.center(), Align2::CENTER_CENTER, ICON_CHECK.codepoint, font, theme.title);
    }

    row.response
}

fn closed_label<T: Copy>(selected: &[T], label: &impl Fn(T) -> String) -> String {
    if selected.is_empty() {
        return t!("filter.any").into_owned();
    }

    if let [only] = selected {
        return label(*only);
    }

    format!("{} {}", selected.len(), t!("filter.selected"))
}
