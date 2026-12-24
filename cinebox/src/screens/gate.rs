//! Stand-ins for screens that cannot load until a service is configured.

use egui::{OpenUrl, Ui};
use egui_material_icons::icons::{ICON_KEY, ICON_OPEN_IN_NEW, ICON_SETTINGS};
use rust_i18n::t;

use crate::app::nav::{NavAction, SettingsPage};
use crate::i18n::tr;
use crate::theme::Theme;
use crate::widgets::button::Tone;
use crate::widgets::page_state::{PageAction, PageState, page_state};

pub(crate) use crate::services::settings_input::{TmdbKeyProblem, tmdb_key_problem};

pub(crate) const TMDB_KEY_URL: &str = "https://www.themoviedb.org/settings/api";

#[derive(Clone, Copy)]
enum TmdbChoice {
    OpenSettings,
    GetKey,
}

/// Explains what is wrong with the key and links to the fix.
pub(crate) fn tmdb_key(ui: &mut Ui, theme: &Theme, problem: TmdbKeyProblem) -> Option<NavAction> {
    let (title, body) = match problem {
        TmdbKeyProblem::Missing => ("gate.tmdb_title", "gate.tmdb_body"),
        TmdbKeyProblem::AccessToken => ("error.tmdb_access_token", "settings.tmdb_key_token"),
        TmdbKeyProblem::BadFormat => ("gate.tmdb_bad_title", "settings.tmdb_key_format"),
    };
    let title = tr(title);
    let body = tr(body);

    let state = PageState {
        icon: ICON_KEY,
        accent: theme.title,
        title: &title,
        body: Some(&body),
        detail: None,
        actions: vec![
            PageAction {
                icon: ICON_SETTINGS,
                label: t!("gate.tmdb_open_settings").into_owned(),
                tone: Tone::Primary,
                value: TmdbChoice::OpenSettings,
            },
            PageAction {
                icon: ICON_OPEN_IN_NEW,
                label: t!("gate.tmdb_get_key").into_owned(),
                tone: Tone::Secondary,
                value: TmdbChoice::GetKey,
            },
        ],
    };

    match page_state(ui, theme, &state)? {
        TmdbChoice::OpenSettings => Some(NavAction::OpenSettingsAt(SettingsPage::Tmdb)),
        TmdbChoice::GetKey => {
            ui.ctx().open_url(OpenUrl::new_tab(TMDB_KEY_URL));
            None
        }
    }
}
