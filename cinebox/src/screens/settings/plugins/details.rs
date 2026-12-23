//! The page of an installed plugin, and the question before it is removed.

use cinebox_core::SecretString;
use cinebox_plugins::{
    Choice, InstallSource, Installed, Language, Setting, SettingKind, SettingValue, StopReason, Update,
};
use egui::Ui;
use egui_material_icons::icons::{ICON_CLOSE, ICON_DELETE, ICON_DOWNLOAD, ICON_PLAY_ARROW, ICON_REFRESH};
use rust_i18n::t;

use super::consent::{self, Consent};
use super::parts::{self, Notice, Status};
use super::{Page, Step, list};
use crate::i18n::errors::UserError;
use crate::screens::settings::controls::{Labeled, TextRow, secret_row, select_row_with, text_row, toggle_row};
use crate::services::plugins::Change;
use crate::services::settings_input::{InputKind, changed_value};
use crate::theme::Theme;
use crate::widgets::combo::Choices;
use crate::widgets::{scroll, text};

const FIELD_GAP: f32 = 10.0;
const GROUP_GAP: f32 = 6.0;

#[derive(Clone, Copy)]
pub(super) struct Shown<'a> {
    pub installed: &'a Installed,
    pub language: Language,
}

/// Returns all that was done in this frame, in the order to carry it out in.
pub(super) fn ui(ui: &mut Ui, theme: &Theme, status: Status<'_>, shown: Shown<'_>) -> Vec<Step> {
    let manifest = shown.installed.manifest();
    let mut steps = Vec::new();

    ui.add_space(GROUP_GAP);
    ui.label(text::note(theme, format!("{} · {}", manifest.version, manifest.id)));
    status.ui(ui, theme);

    scroll::vertical(ui, ("settings-plugin", manifest.id.as_str()), |ui| {
        ui.spacing_mut().item_spacing.y = FIELD_GAP;
        steps = body(ui, theme, status, shown);
    });

    // A click on a button also ends the typing in a field, and the button may need what was typed.
    steps.sort_by_key(|step| !matches!(step, Step::Set { .. }));

    steps
}

fn body(ui: &mut Ui, theme: &Theme, status: Status<'_>, shown: Shown<'_>) -> Vec<Step> {
    let Shown { installed, language } = shown;
    let manifest = installed.manifest();
    let mut steps = Vec::new();

    show_health(ui, theme, status, installed);

    let mut is_on = installed.is_on();

    if toggle_row(ui, theme, &t!("plugins.enabled"), None, &mut is_on) {
        steps.push(Step::Change(list::switched(installed)));
    }

    steps.extend(update(ui, theme, installed));

    for setting in &manifest.settings {
        steps.extend(ui.push_id(&setting.key, |ui| field(ui, theme, shown, setting)).inner);
    }

    ui.add_space(GROUP_GAP);
    parts::additions(ui, theme, manifest, language);
    parts::sites(ui, theme, manifest, installed.hosts());
    parts::block(ui, theme, &t!("plugins.source"), text::row_title(theme, installed.source().to_string()));
    parts::warnings(ui, theme, manifest);
    ui.add_space(GROUP_GAP);

    let is_from_link = matches!(installed.source(), InstallSource::Link(_));

    if is_from_link && parts::button(ui, theme, ICON_REFRESH, &t!("plugins.check_update"), false) {
        steps.push(Step::CheckUpdate(manifest.id.clone()));
    }

    if parts::button(ui, theme, ICON_DELETE, &t!("plugins.remove"), false) {
        steps.push(Step::Open(Page::Removal(manifest.id.clone())));
    }

    steps
}

/// Why the plugin does not run, or else what it failed at last.
fn show_health(ui: &mut Ui, theme: &Theme, status: Status<'_>, installed: &Installed) {
    if let Some(reason) = installed.stop_reason() {
        let hint = if installed.is_on() { t!("plugins.restart_hint") } else { t!("plugins.turn_on_hint") };
        parts::trouble(ui, theme, &UserError::from(reason));

        if helps_to_restart(reason) {
            ui.label(text::note(theme, hint));
        }

        return;
    }

    // The status tells how the button pressed just now has ended.
    if matches!(status.notice, Some(Notice::Done | Notice::Failed(_))) {
        return;
    }

    if let Some(error) = installed.last_error() {
        parts::last_error(ui, theme, &UserError::from(error));
    }
}

fn helps_to_restart(reason: &StopReason) -> bool {
    let is_lasting =
        matches!(reason, StopReason::Changed | StopReason::Damaged | StopReason::CannotCompile(_) | StopReason::NoRoom);

    !is_lasting
}

/// The version that waits, or the one that could not start.
fn update(ui: &mut Ui, theme: &Theme, installed: &Installed) -> Option<Step> {
    if let Some(refused) = installed.refused_update() {
        let named = refused.version().map(|version| t!("plugins.refused_version", version = version));
        let title = named.unwrap_or_else(|| t!("plugins.refused"));

        parts::block(ui, theme, &title, text::note(theme, UserError::from(refused.reason()).summary()));
    }

    let update = installed.update()?;
    let version = &update.manifest().version;
    let is_same_version = consent::is_same_version(installed, update);
    let title = if is_same_version { t!("plugins.other_code") } else { t!("plugins.new_version", version = version) };
    ui.label(text::row_title(theme, title));

    if !parts::button(ui, theme, ICON_DOWNLOAD, &t!("plugins.update"), true) {
        return None;
    }

    Some(take_update(installed, update))
}

/// The user is asked first when the new version wants more than was agreed to.
fn take_update(installed: &Installed, update: &Update) -> Step {
    if !update.is_ready() {
        return Step::Open(Page::Consent(Consent::to_update(installed, update)));
    }

    Step::Change(Change::Update { plugin: installed.manifest().id.clone(), update: Box::new(update.clone()) })
}

fn field(ui: &mut Ui, theme: &Theme, shown: Shown<'_>, setting: &Setting) -> Option<Step> {
    match &setting.kind {
        SettingKind::Text => text_field(ui, theme, shown, setting, InputKind::Plain),
        SettingKind::Url => text_field(ui, theme, shown, setting, InputKind::Url),
        SettingKind::Secret => secret_field(ui, theme, shown, setting),
        SettingKind::Toggle => toggle_field(ui, theme, shown, setting),
        SettingKind::Select(options) => select_field(ui, theme, shown, setting, options),
        SettingKind::Action => action_field(ui, theme, shown, setting),
        _ => None,
    }
}

fn text_field(ui: &mut Ui, theme: &Theme, shown: Shown<'_>, setting: &Setting, kind: InputKind) -> Option<Step> {
    let stored = stored_text(shown.installed, setting);
    let label = setting.title.get(shown.language);
    let placeholder = if kind == InputKind::Url { "http://192.168.1.10:8080" } else { "" };
    let row = TextRow { label, hint: None, placeholder, purpose: kind.text_purpose() };
    let changed = changed_value(text_row(ui, theme, row, stored), kind, stored)?;

    Some(set(shown.installed, setting, changed.into()))
}

fn secret_field(ui: &mut Ui, theme: &Theme, shown: Shown<'_>, setting: &Setting) -> Option<Step> {
    let secret = SecretString::from(stored_text(shown.installed, setting));
    let typed = secret_row(ui, theme, setting.title.get(shown.language), None, &secret);
    let changed = changed_value(typed, InputKind::Raw, secret.expose())?;

    Some(set(shown.installed, setting, changed.into()))
}

fn toggle_field(ui: &mut Ui, theme: &Theme, shown: Shown<'_>, setting: &Setting) -> Option<Step> {
    let stored = shown.installed.setting(&setting.key).and_then(SettingValue::as_toggle);
    let mut is_on = stored.unwrap_or(false);
    let is_changed = toggle_row(ui, theme, setting.title.get(shown.language), None, &mut is_on);

    is_changed.then(|| set(shown.installed, setting, is_on.into()))
}

fn select_field(ui: &mut Ui, theme: &Theme, shown: Shown<'_>, setting: &Setting, options: &[Choice]) -> Option<Step> {
    let title_of = |id: &str| {
        let title = options.iter().find(|option| option.id == id).map(|option| option.title.get(shown.language));
        title.map_or_else(|| t!("plugins.not_chosen").into_owned(), str::to_owned)
    };

    // An empty text clears the setting, so it stands for no choice.
    let ids: Vec<&str> = std::iter::once("").chain(options.iter().map(|option| option.id.as_str())).collect();
    let choices = Choices { options: &ids, label: title_of };
    let labeled = Labeled { id: &setting.key, label: setting.title.get(shown.language), hint: None };
    let mut chosen = stored_text(shown.installed, setting);
    let is_changed = select_row_with(ui, theme, labeled, &mut chosen, choices);

    is_changed.then(|| set(shown.installed, setting, chosen.into()))
}

fn action_field(ui: &mut Ui, theme: &Theme, shown: Shown<'_>, setting: &Setting) -> Option<Step> {
    let label = setting.title.get(shown.language);

    // A plugin that is turned off answers nothing.
    let is_on = shown.installed.is_on();
    let is_pressed = ui.add_enabled_ui(is_on, |ui| parts::button(ui, theme, ICON_PLAY_ARROW, label, false)).inner;

    is_pressed.then(|| Step::Run { plugin: shown.installed.manifest().id.clone(), setting: setting.key.clone() })
}

/// Empty when the user has not filled the setting in.
fn stored_text<'a>(installed: &'a Installed, setting: &Setting) -> &'a str {
    installed.setting(&setting.key).and_then(SettingValue::as_text).unwrap_or_default()
}

fn set(installed: &Installed, setting: &Setting, value: SettingValue) -> Step {
    Step::Set { plugin: installed.manifest().id.clone(), key: setting.key.clone(), value }
}

pub(super) fn removal(ui: &mut Ui, theme: &Theme, status: Status<'_>, shown: Shown<'_>) -> Option<Step> {
    status.ui(ui, theme);

    let mut step = None;
    scroll::vertical(ui, "settings-plugin-removal", |ui| step = question(ui, theme, shown));

    step
}

fn question(ui: &mut Ui, theme: &Theme, shown: Shown<'_>) -> Option<Step> {
    let manifest = shown.installed.manifest();
    ui.spacing_mut().item_spacing.y = FIELD_GAP;
    ui.label(text::title(theme, manifest.name.get(shown.language), theme.text_section));
    ui.label(text::note(theme, t!("plugins.removal_hint")));

    let is_agreed = parts::button(ui, theme, ICON_DELETE, &t!("plugins.remove"), true);
    let is_cancelled = parts::button(ui, theme, ICON_CLOSE, &t!("plugins.cancel"), false);

    if is_agreed {
        return Some(Step::Change(Change::Remove(manifest.id.clone())));
    }

    is_cancelled.then_some(Step::Back)
}
