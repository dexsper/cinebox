//! Rows that show one setting each and let the user change it, described as data.

use cinebox_core::{SecretString, Settings};
use egui::Ui;

use super::controls::{Labeled, TextRow, secret_row, text_row, toggle_row};
use crate::i18n::tr;
use crate::services::Services;
use crate::services::settings_input::{InputKind, changed_value};
use crate::theme::Theme;
use crate::widgets::field;

/// Returns the i18n key of a warning shown under the committed value.
pub(super) type Check = fn(&str) -> Option<&'static str>;

/// Paints a caption and the options under it; `true` when the user picked another.
pub(super) type Choose = fn(&mut Ui, &Theme, Labeled<'_>, &mut Settings) -> bool;

pub(super) enum Field {
    Toggle {
        label: &'static str,

        hint: Option<&'static str>,

        get: fn(&Settings) -> bool,

        set: fn(&mut Settings, bool),

        /// While this returns `true` the toggle shows on and takes no clicks; the stored value is kept.
        forced: Option<fn(&Settings) -> bool>,
    },

    Text {
        label: &'static str,
        hint: Option<&'static str>,
        placeholder: &'static str,
        kind: InputKind,
        check: Option<Check>,
        get: fn(&Settings) -> String,
        set: fn(&mut Settings, String),
    },

    Secret {
        label: &'static str,
        hint: Option<&'static str>,
        kind: InputKind,
        check: Option<Check>,
        get: fn(&Settings) -> SecretString,
        set: fn(&mut Settings, SecretString),
    },

    /// One or several of a list of options.
    Choice { id: &'static str, label: &'static str, hint: Option<&'static str>, choose: Choose },

    /// `field`, while `visible` says that it has a use.
    When { visible: fn(&Services) -> bool, field: &'static Self },
}

fn show_check(ui: &mut Ui, theme: &Theme, check: Option<Check>, value: &str) {
    let Some(key) = check.and_then(|check| check(value)) else { return };

    field::warning(ui, theme, &tr(key));
}

/// `true` when the user changed the setting.
fn paint_field(ui: &mut Ui, svc: &mut Services, theme: &Theme, field: &Field) -> bool {
    match field {
        Field::Toggle { label, hint, get, set, forced } => {
            let label_text = tr(label);
            let hint_text = hint.map(tr);

            if forced.is_some_and(|forced| forced(&svc.settings)) {
                let mut shown = true;
                ui.add_enabled_ui(false, |ui| toggle_row(ui, theme, &label_text, hint_text.as_deref(), &mut shown));
                return false;
            }

            let mut value = get(&svc.settings);

            if !toggle_row(ui, theme, &label_text, hint_text.as_deref(), &mut value) {
                return false;
            }

            set(&mut svc.settings, value);
            true
        }
        Field::Text { label, hint, placeholder, kind, check, get, set } => {
            let value = get(&svc.settings);
            let label_text = tr(label);

            let hint_text = hint.map(tr);
            let purpose = kind.text_purpose();

            let row = TextRow { label: &label_text, hint: hint_text.as_deref(), placeholder, purpose };
            let draft = text_row(ui, theme, row, &value);

            show_check(ui, theme, *check, &value);
            let Some(next) = changed_value(draft, *kind, &value) else { return false };

            set(&mut svc.settings, next);
            true
        }
        Field::Secret { label, hint, kind, check, get, set } => {
            let value = get(&svc.settings);
            let hint_text = hint.map(tr);

            let draft = secret_row(ui, theme, &tr(label), hint_text.as_deref(), &value);

            show_check(ui, theme, *check, value.expose());
            let Some(next) = changed_value(draft, *kind, value.expose()) else { return false };

            set(&mut svc.settings, SecretString::from(next));
            true
        }
        Field::Choice { id, label, hint, choose } => {
            let label_text = tr(label);
            let hint_text = hint.map(tr);
            let labeled = Labeled { id, label: &label_text, hint: hint_text.as_deref() };

            choose(ui, theme, labeled, &mut svc.settings)
        }
        Field::When { visible, field } => visible(svc) && paint_field(ui, svc, theme, field),
    }
}

/// Paints the rows in order and saves the settings if the user changed one.
pub(super) fn show(ui: &mut Ui, svc: &mut Services, theme: &Theme, fields: &[Field]) {
    let mut is_changed = false;

    for field in fields {
        is_changed |= paint_field(ui, svc, theme, field);
    }

    if is_changed {
        svc.persist();
    }
}
