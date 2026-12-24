//! Centered empty and error states: icon, title, explanation, buttons.

use egui::{Align2, Color32, FontId, Id, Label, Sense, Ui, Vec2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::{ICON_ERROR, ICON_REFRESH, ICON_SETTINGS};
use rust_i18n::t;

use super::button::{self, Opts, Tone};
use super::text;
use crate::app::nav::{NavAction, SettingsPage};
use crate::i18n::errors::UserError;
use crate::theme::Theme;

const BADGE: f32 = 64.0;
const BADGE_GAP: f32 = 16.0;
/// Height of the icon badge and its gap above the title.
#[cfg(test)]
pub(crate) const BADGE_BLOCK: f32 = BADGE + BADGE_GAP;
const BUTTON_MIN_W: f32 = 140.0;
const BUTTON_GAP: f32 = 8.0;

pub(crate) struct PageAction<T> {
    pub icon: MaterialIcon,
    pub label: String,
    pub tone: Tone,
    pub value: T,
}

pub(crate) struct PageState<'a, T> {
    pub icon: MaterialIcon,
    pub accent: Color32,
    pub title: &'a str,
    pub body: Option<&'a str>,
    /// Technical small print (error chain), selectable for copying.
    pub detail: Option<&'a str>,
    pub actions: Vec<PageAction<T>>,
}

/// Returns the `value` of the clicked button.
pub(crate) fn page_state<T: Copy>(ui: &mut Ui, theme: &Theme, state: &PageState<'_, T>) -> Option<T> {
    super::in_remaining(ui, |ui| state_body(ui, theme, state)).flatten()
}

/// What the viewer picked on an [`error_page`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ErrorChoice {
    Retry,
    Fix(SettingsPage),
}

impl ErrorChoice {
    /// Navigation for "Open settings"; Retry is up to the screen.
    #[must_use]
    pub(crate) fn nav(self) -> Option<NavAction> {
        let Self::Fix(page) = self else {
            return None;
        };

        Some(NavAction::OpenSettingsAt(page))
    }
}

/// What the button that opens `page` says.
#[must_use]
pub(crate) fn fix_label(page: SettingsPage) -> String {
    match page {
        SettingsPage::General | SettingsPage::Parser | SettingsPage::TorrServer | SettingsPage::Tmdb => {
            t!("common.open_settings").into_owned()
        }
        SettingsPage::Plugins => t!("sources.plugin_settings").into_owned(),
    }
}

/// Error with Retry, plus "Open settings" when a settings page can fix it.
pub(crate) fn error_page(ui: &mut Ui, theme: &Theme, error: &UserError) -> Option<ErrorChoice> {
    let mut actions = Vec::new();
    if let Some(page) = error.fix {
        actions.push(fix_action(page));
    }

    actions.push(retry_action());

    let state = PageState {
        icon: ICON_ERROR,
        accent: theme.err,
        title: &error.title,
        body: error.hint.as_deref(),
        detail: error.detail.as_deref(),
        actions,
    };

    page_state(ui, theme, &state)
}

/// The Retry of an [`error_page`] on its own, as under a list whose next page failed.
pub(crate) fn retry_button(ui: &mut Ui, theme: &Theme) -> bool {
    lone_button(ui, theme, &retry_action())
}

/// The button of an [`error_page`] that opens the settings `page`, beside a [`retry_button`].
pub(crate) fn fix_button(ui: &mut Ui, theme: &Theme, page: SettingsPage) -> bool {
    lone_button(ui, theme, &fix_action(page))
}

fn lone_button(ui: &mut Ui, theme: &Theme, action: &PageAction<ErrorChoice>) -> bool {
    let opts = action_opts(ui, theme, action, vec2(BUTTON_MIN_W, super::combo::HEIGHT));

    button::icon_label(ui, theme, action.icon, &action.label, opts)
}

fn fix_action(page: SettingsPage) -> PageAction<ErrorChoice> {
    PageAction { icon: ICON_SETTINGS, label: fix_label(page), tone: Tone::Primary, value: ErrorChoice::Fix(page) }
}

fn retry_action() -> PageAction<ErrorChoice> {
    PageAction {
        icon: ICON_REFRESH,
        label: t!("common.retry").into_owned(),
        tone: Tone::Secondary,
        value: ErrorChoice::Retry,
    }
}

fn state_body<T: Copy>(ui: &mut Ui, theme: &Theme, state: &PageState<'_, T>) -> Option<T> {
    icon_badge(ui, theme, state.icon, state.accent);
    ui.add_space(BADGE_GAP);
    ui.label(text::title(theme, state.title, theme.text_display));

    if let Some(body) = state.body {
        ui.add_space(6.0);
        ui.label(text::plain(body, theme.text_body, theme.muted_bright));
    }

    if let Some(detail) = state.detail {
        ui.add_space(8.0);
        ui.add(Label::new(text::caption(theme, detail)).selectable(true));
    }

    if state.actions.is_empty() {
        return None;
    }

    ui.add_space(20.0);
    action_row(ui, theme, &state.actions)
}

fn icon_badge(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, accent: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(BADGE), Sense::hover());
    let center = rect.center();
    let glyph = FontId::new(theme.text_icon_lg * 1.4, icon.font_family());

    let painter = ui.painter();
    painter.circle_filled(center, BADGE / 2.0, theme.input_bg);
    painter.text(center, Align2::CENTER_CENTER, icon.codepoint, glyph, accent);
}

/// Buttons side by side, centered. Each button's width is only known after
/// it is laid out, so the row width is remembered from the previous frame.
fn action_row<T: Copy>(ui: &mut Ui, theme: &Theme, actions: &[PageAction<T>]) -> Option<T> {
    if crate::platform::compact(ui.ctx()).is_some() {
        return touch_actions(ui, theme, actions);
    }

    let id = ui.id().with("page-actions");
    let remembered = ui.ctx().data(|d| d.get_temp::<f32>(id));
    let row_w = remembered.unwrap_or(ui.available_width());
    let indent = ((ui.available_width() - row_w) / 2.0).max(0.0);

    let mut picked = None;
    let row = ui.horizontal(|ui| {
        ui.add_space(indent);
        ui.spacing_mut().item_spacing.x = BUTTON_GAP;
        for action in actions {
            let opts = action_opts(ui, theme, action, vec2(BUTTON_MIN_W, super::combo::HEIGHT));
            if button::icon_label(ui, theme, action.icon, &action.label, opts) {
                picked = Some(action.value);
            }
        }
    });

    let measured = row.response.rect.width() - indent;
    remember_row_width(ui, id, remembered, measured);
    picked
}

/// On a phone: tap-sized buttons in a centered row when it fits the width,
/// otherwise stacked, each as wide as the page body.
fn touch_actions<T: Copy>(ui: &mut Ui, theme: &Theme, actions: &[PageAction<T>]) -> Option<T> {
    let available = ui.available_width();
    let spans = actions.iter().map(|action| {
        let opts = action_opts(ui, theme, action, vec2(BUTTON_MIN_W, button::TOUCH_H));
        button::icon_label_width(ui, theme, action.icon, &action.label, opts) + BUTTON_GAP
    });
    let row_w = spans.sum::<f32>() - BUTTON_GAP;
    let mut picked = None;

    if row_w <= available {
        ui.horizontal(|ui| {
            ui.add_space((available - row_w) / 2.0);
            ui.spacing_mut().item_spacing.x = BUTTON_GAP;
            for action in actions {
                let opts = action_opts(ui, theme, action, vec2(BUTTON_MIN_W, button::TOUCH_H));
                if button::icon_label(ui, theme, action.icon, &action.label, opts) {
                    picked = Some(action.value);
                }
            }
        });

        return picked;
    }

    ui.spacing_mut().item_spacing.y = BUTTON_GAP;
    for action in actions {
        let opts = action_opts(ui, theme, action, vec2(available, button::TOUCH_H));
        if button::icon_label(ui, theme, action.icon, &action.label, opts) {
            picked = Some(action.value);
        }
    }

    picked
}

fn remember_row_width(ui: &Ui, id: Id, remembered: Option<f32>, measured: f32) {
    let same = remembered.is_some_and(|width| (width - measured).abs() < 0.5);
    if same {
        return;
    }

    ui.ctx().data_mut(|d| d.insert_temp(id, measured));
    ui.ctx().request_repaint();
}

/// A button `size` tall at most, however tall its icon's font row runs.
fn action_opts<T>(ui: &Ui, theme: &Theme, action: &PageAction<T>, size: Vec2) -> Opts {
    let pad_y = button::icon_label_pad_y(ui, theme, action.icon, size.y);
    let opts = match action.tone {
        Tone::Primary => Opts::primary(size),
        Tone::Secondary => Opts::secondary(size),
    };

    opts.pad_y(pad_y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_error_offers_the_plugin_settings() {
        let _guard = crate::i18n::lock_locale();

        assert_eq!(fix_label(SettingsPage::Plugins), t!("sources.plugin_settings"));
    }

    #[test]
    fn other_errors_offer_to_open_settings() {
        let _guard = crate::i18n::lock_locale();

        assert_eq!(fix_label(SettingsPage::Parser), t!("common.open_settings"));
    }
}
