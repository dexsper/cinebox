//! What the pages of plugins have in common.

use std::borrow::Cow;

use cinebox_plugins::{HostPattern, Language, Manifest, SettingKind, Text, UpdateCheck};
use egui::{RichText, Sense, Ui, UiBuilder, Vec2};
use egui_material_icons::MaterialIcon;
use rust_i18n::t;

use crate::i18n::errors::UserError;
use crate::screens::settings::controls::action_button;
use crate::theme::Theme;
use crate::widgets::{self, button, focus, text};

const BLOCK_GAP: f32 = 3.0;
const STATUS_GAP: f32 = 8.0;
/// How much of an error is shown, in characters. A plugin may say pages of text, and the log has them all.
const MAX_ERROR_CHARS: usize = 300;

/// How something the user asked for has ended.
#[derive(Debug)]
pub(super) enum Notice {
    /// A button of the plugin did its work.
    Done,
    Checked(UpdateCheck),
    Failed(UserError),
}

/// Shown above the page's scroll area, so it is seen wherever the page is scrolled to.
#[derive(Clone, Copy)]
pub(super) struct Status<'a> {
    pub busy: Option<&'a str>,
    pub notice: Option<&'a Notice>,
}

impl Status<'_> {
    pub(super) fn ui(self, ui: &mut Ui, theme: &Theme) {
        let top = ui.cursor().top();
        self.lines(ui, theme);
        let height = ui.cursor().top() - top;

        let id = ui.id().with("status-height");
        let before = ui.data_mut(|data| data.get_temp_mut_or(id, height).to_owned());
        ui.data_mut(|data| data.insert_temp(id, height));

        // The lines push the page down, and the button pressed just now may be at its lower edge.
        if (height - before).abs() > f32::EPSILON {
            focus::reveal_again(ui.ctx());
        }
    }

    fn lines(self, ui: &mut Ui, theme: &Theme) {
        ui.add_space(STATUS_GAP);

        if let Some(busy) = self.busy {
            widgets::busy_line(ui, theme, busy);
            ui.add_space(STATUS_GAP);
        }

        let Some(notice) = self.notice else { return };

        match notice {
            Notice::Done => {
                ui.label(text::success(theme, t!("plugins.done")));
            }
            Notice::Checked(check) => {
                ui.label(checked(theme, check));
            }
            Notice::Failed(error) => trouble(ui, theme, error),
        }

        ui.add_space(STATUS_GAP);
    }
}

fn checked(theme: &Theme, check: &UpdateCheck) -> RichText {
    match check {
        UpdateCheck::UpToDate => text::success(theme, t!("plugins.up_to_date")),
        UpdateCheck::Ready => text::success(theme, t!("plugins.updated")),
        UpdateCheck::NeedsConsent => text::note(theme, t!("plugins.needs_consent")),
        UpdateCheck::Older(version) => text::note(theme, t!("plugins.older", version = version)),
        UpdateCheck::Refused => text::error(theme, t!("plugins.refused")),
        _ => text::note(theme, t!("plugins.done")),
    }
}

/// A failure with the technical reason under it: the author of the plugin needs it, and often is the one who looks.
pub(super) fn trouble(ui: &mut Ui, theme: &Theme, error: &UserError) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = BLOCK_GAP;
        ui.label(text::error(theme, cut(&error.summary())));

        if let Some(detail) = &error.detail {
            ui.label(text::caption(theme, cut(detail)));
        }
    });
}

fn cut(message: &str) -> Cow<'_, str> {
    match message.char_indices().nth(MAX_ERROR_CHARS) {
        Some((end, _)) => Cow::Owned(format!("{}…", message[..end].trim_end())),
        None => Cow::Borrowed(message),
    }
}

/// A button that keeps the D-pad when a line appears or goes away above it.
pub(super) fn button(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, label: &str, is_main: bool) -> bool {
    // egui tells buttons apart by their order on the page, unless the area around one has an id of its own.
    let area = UiBuilder::new().id(ui.id().with(("button", label)));

    let shown = fitted(ui, theme, icon, label);

    ui.scope_builder(area, |ui| action_button(ui, theme, icon, &shown, is_main)).inner
}

/// `label` cut to the width of the page. A button does not wrap, and a wider one would widen all that is below it.
fn fitted<'a>(ui: &Ui, theme: &Theme, icon: MaterialIcon, label: &'a str) -> Cow<'a, str> {
    let opts = button::Opts::primary(Vec2::ZERO);
    let room = ui.available_width();
    let has_room = |text: &str| button::icon_label_width(ui, theme, icon, text, opts) <= room;

    if has_room(label) {
        return Cow::Borrowed(label);
    }

    let shortened = |end: usize| format!("{}…", label[..end].trim_end());
    let ends: Vec<usize> = label.char_indices().map(|(at, _)| at).collect();
    let fitting = ends.partition_point(|&end| has_room(&shortened(end)));
    let end = ends.get(fitting.saturating_sub(1)).copied().unwrap_or_default();

    Cow::Owned(shortened(end))
}

/// What the plugin failed at last, long after it did.
pub(super) fn last_error(ui: &mut Ui, theme: &Theme, error: &UserError) {
    titled(ui, theme, &t!("plugins.last_error"), |ui| trouble(ui, theme, error));
}

pub(super) fn block(ui: &mut Ui, theme: &Theme, title: &str, body: RichText) {
    titled(ui, theme, title, |ui| {
        ui.label(body);
    });
}

/// The D-pad stops here, or a long page could not be scrolled to it.
fn titled(ui: &mut Ui, theme: &Theme, title: &str, add_body: impl FnOnce(&mut Ui)) {
    let shown = ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = BLOCK_GAP;
        ui.label(text::field_label(theme, title));
        add_body(ui);
    });

    let stop = ui.interact(shown.response.rect, ui.id().with(("block", title)), Sense::focusable_noninteractive());
    focus::track(&stop);
}

/// What the plugin brings to the app.
pub(super) fn additions(ui: &mut Ui, theme: &Theme, manifest: &Manifest, language: Language) {
    let sections = titles(manifest.sections.iter().map(|section| &section.title), language);
    let sources = titles(manifest.sources.iter().map(|source| &source.title), language);
    let search = titles(manifest.search.iter().map(|tab| &tab.title), language);

    let lines = [
        sections.map(|names| t!("plugins.adds_sections", names = names)),
        sources.map(|names| t!("plugins.adds_sources", names = names)),
        search.map(|names| t!("plugins.adds_search", names = names)),
    ];
    let lines: Vec<_> = lines.into_iter().flatten().collect();

    if lines.is_empty() {
        return;
    }

    block(ui, theme, &t!("plugins.adds"), text::row_title(theme, lines.join("\n")));
}

fn titles<'a>(titles: impl Iterator<Item = &'a Text>, language: Language) -> Option<String> {
    let names: Vec<&str> = titles.map(|title| title.get(language)).collect();

    (!names.is_empty()).then(|| names.join(", "))
}

/// Where the plugin goes on the network, with a warning when that is anywhere.
pub(super) fn sites(ui: &mut Ui, theme: &Theme, manifest: &Manifest, hosts: &[HostPattern]) {
    let title = t!("plugins.sites");

    if hosts.iter().any(HostPattern::is_any) {
        block(ui, theme, &title, text::error(theme, t!("plugins.any_site")));
        return;
    }

    if hosts.is_empty() {
        block(ui, theme, &title, text::row_title(theme, t!("plugins.no_sites")));
    } else {
        block(ui, theme, &title, text::row_title(theme, host_names(hosts)));
    }

    if manifest.settings.iter().any(|setting| setting.kind == SettingKind::Url) {
        ui.label(text::caption(theme, t!("plugins.own_servers")));
    }
}

pub(super) fn host_names(hosts: &[HostPattern]) -> String {
    let names: Vec<String> = hosts.iter().map(HostPattern::to_string).collect();

    names.join(", ")
}

/// What the author of the plugin should look at.
pub(super) fn warnings(ui: &mut Ui, theme: &Theme, manifest: &Manifest) {
    if manifest.warnings.is_empty() {
        return;
    }

    let lines: Vec<String> = manifest.warnings.iter().map(ToString::to_string).collect();
    block(ui, theme, &t!("plugins.warnings"), text::caption(theme, lines.join("\n")));
}
