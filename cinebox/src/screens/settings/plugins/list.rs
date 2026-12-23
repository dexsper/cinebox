//! The installed plugins and the ways to add one.

use cinebox_plugins::{Installed, Language, PluginId, Update};
use egui::Ui;
use egui_material_icons::icons::{ICON_ADD_LINK, ICON_EXTENSION, ICON_FOLDER_OPEN, ICON_REFRESH};
use rust_i18n::t;

use super::parts::{self, Status};
use super::{Page, Step};
use crate::i18n::errors::UserError;
use crate::platform::{self, TextPurpose};
use crate::screens::settings::controls::{NavRow, SwitchRow, TextRow, nav_header, nav_switch_row, text_row};
use crate::services::jobs::JobError;
use crate::services::plugins::{Access, Change};
use crate::theme::Theme;
use crate::widgets::{self, focus, scroll, text};

const ROW_GAP: f32 = 4.0;
const FORM_GAP: f32 = 10.0;

pub(super) struct Shown<'a> {
    pub access: &'a Access,
    /// Whether the user is adding a plugin. The first one opens the plugins, and the page stays as it is meanwhile.
    pub is_adding: bool,
    /// What is typed into the field for a link.
    pub link: &'a mut String,
    /// The plugin whose page was just left.
    pub left: Option<&'a PluginId>,
    pub language: Language,
}

pub(super) fn ui(ui: &mut Ui, theme: &Theme, status: Status<'_>, shown: Shown<'_>) -> Option<Step> {
    if nav_header(ui, theme, &t!("settings.plugins")) {
        return Some(Step::Back);
    }

    status.ui(ui, theme);
    let mut step = None;

    scroll::vertical(ui, "settings-plugins", |ui| {
        let Shown { access, is_adding, link, left, language } = shown;

        let plugins = match access {
            Access::Open(registry) => registry.installed(),
            Access::Closed => Vec::new(),
            Access::Opening(_) if is_adding => Vec::new(),
            Access::Opening(_) => {
                widgets::busy_line(ui, theme, &t!("common.loading"));
                return;
            }
            Access::Failed(error) => {
                step = failure(ui, theme, error);
                return;
            }
        };

        let on_row = rows(ui, theme, &plugins, left, language);
        step = on_row.or(form(ui, theme, link));
    });

    step
}

fn failure(ui: &mut Ui, theme: &Theme, error: &JobError) -> Option<Step> {
    parts::trouble(ui, theme, &UserError::from(error));
    ui.add_space(FORM_GAP);

    parts::button(ui, theme, ICON_REFRESH, &t!("common.retry"), true).then_some(Step::Reopen)
}

fn rows(
    ui: &mut Ui,
    theme: &Theme,
    plugins: &[Installed],
    left: Option<&PluginId>,
    language: Language,
) -> Option<Step> {
    let mut step = None;
    ui.spacing_mut().item_spacing.y = ROW_GAP;

    for installed in plugins {
        let used = plugin_row(ui, theme, installed, language);
        if left == Some(&installed.manifest().id) {
            focus::prefer(&used.row);
        }

        step = step.or(row_step(installed, &used));
    }

    if plugins.is_empty() {
        ui.label(text::note(theme, t!("plugins.none")));
    }

    ui.add_space(FORM_GAP);

    step
}

fn plugin_row(ui: &mut Ui, theme: &Theme, installed: &Installed, language: Language) -> SwitchRow {
    let subtitle = subtitle(installed);
    let nav = NavRow {
        icon: ICON_EXTENSION,
        title: installed.manifest().name.get(language),
        subtitle: &subtitle,
        id: "plugin",
        is_cut: true,
    };

    let id = installed.manifest().id.as_str();

    ui.push_id(id, |ui| nav_switch_row(ui, theme, &nav, installed.is_on())).inner
}

fn row_step(installed: &Installed, used: &SwitchRow) -> Option<Step> {
    if used.is_switched {
        return Some(Step::Change(switched(installed)));
    }

    used.row.clicked().then(|| Step::Open(Page::Plugin(installed.manifest().id.clone())))
}

pub(super) fn switched(installed: &Installed) -> Change {
    let plugin = installed.manifest().id.clone();

    if installed.is_on() { Change::TurnOff(plugin) } else { Change::TurnOn(plugin) }
}

/// The version and where it came from, unless something about the plugin needs a look.
fn subtitle(installed: &Installed) -> String {
    if installed.stop_reason().is_some() {
        return t!("plugins.stopped").into_owned();
    }

    if installed.update().is_some_and(|update: &Update| !update.is_ready()) {
        return t!("plugins.update_waits").into_owned();
    }

    format!("{} · {}", installed.manifest().version, installed.source())
}

fn form(ui: &mut Ui, theme: &Theme, link: &mut String) -> Option<Step> {
    ui.spacing_mut().item_spacing.y = FORM_GAP;

    let label = t!("plugins.link");
    let hint = t!("plugins.link_hint");
    let row = TextRow {
        label: &label,
        hint: Some(&hint),
        placeholder: "example.com/plugin/index.ts",
        purpose: TextPurpose::Url,
    };

    if let Some(typed) = text_row(ui, theme, row, link) {
        typed.trim().clone_into(link);
    }

    let is_added = parts::button(ui, theme, ICON_ADD_LINK, &t!("plugins.add_link"), true);
    let can_pick = platform::device(ui.ctx()).can_pick_file();
    let is_picked = can_pick && parts::button(ui, theme, ICON_FOLDER_OPEN, &t!("plugins.add_file"), false);

    if is_added && !link.is_empty() {
        return Some(Step::Look(link.clone()));
    }

    is_picked.then_some(Step::PickFile)
}
