//! What a plugin is and what it asks for, before the user lets it in.

use cinebox_plugins::{Candidate, HostPattern, Installed, Language, Manifest, OldData, PluginId, Relation, Update};
use egui::Ui;
use egui_material_icons::icons::{ICON_CLOSE, ICON_DOWNLOAD};
use rust_i18n::t;

use super::Step;
use super::parts::{self, Status};
use crate::screens::settings::controls::{nav_header, toggle_row};
use crate::services::plugins::Change;
use crate::theme::Theme;
use crate::widgets::{scroll, text};

const GAP: f32 = 10.0;

#[derive(Debug)]
pub(super) struct Consent {
    offer: Offer,
    /// The answer to whether a file from who knows whom may go on with the old passwords. Asked only then.
    is_data_kept: bool,
}

#[derive(Debug)]
enum Offer {
    Install(Box<Candidate>),
    /// The new version of an installed plugin, with the hosts nobody has agreed to yet.
    Update {
        plugin: PluginId,
        update: Box<Update>,
        new_hosts: Vec<HostPattern>,
        is_same_version: bool,
    },
}

impl Consent {
    pub(super) fn to_install(candidate: Box<Candidate>) -> Self {
        Self { offer: Offer::Install(candidate), is_data_kept: false }
    }

    pub(super) fn to_update(installed: &Installed, update: &Update) -> Self {
        let offer = Offer::Update {
            plugin: installed.manifest().id.clone(),
            update: Box::new(update.clone()),
            new_hosts: installed.new_hosts(),
            is_same_version: is_same_version(installed, update),
        };

        Self { offer, is_data_kept: false }
    }

    fn manifest(&self) -> &Manifest {
        match &self.offer {
            Offer::Install(candidate) => candidate.manifest(),
            Offer::Update { update, .. } => update.manifest(),
        }
    }

    fn asks_about_data(&self) -> bool {
        match &self.offer {
            Offer::Install(candidate) => candidate.has_unknown_author(),
            Offer::Update { .. } => false,
        }
    }

    pub(super) fn into_change(self) -> Change {
        let is_kept = self.is_data_kept || !self.asks_about_data();

        match self.offer {
            Offer::Install(candidate) => {
                let old_data = if is_kept { OldData::Keep } else { OldData::Erase };
                Change::Install { candidate, old_data }
            }
            Offer::Update { plugin, update, .. } => Change::Update { plugin, update },
        }
    }
}

/// Whether other code has come under the version that is installed. An author gives new code a new version.
pub(super) fn is_same_version(installed: &Installed, update: &Update) -> bool {
    installed.manifest().version.cmp_precedence(&update.manifest().version).is_eq()
}

pub(super) fn ui(
    ui: &mut Ui,
    theme: &Theme,
    status: Status<'_>,
    consent: &mut Consent,
    language: Language,
) -> Option<Step> {
    let title = match &consent.offer {
        Offer::Install(_) => t!("plugins.installation"),
        Offer::Update { .. } => t!("plugins.updating"),
    };

    if nav_header(ui, theme, &title) {
        return Some(Step::Back);
    }

    status.ui(ui, theme);
    let mut step = None;

    scroll::vertical(ui, "settings-plugin-consent", |ui| {
        ui.spacing_mut().item_spacing.y = GAP;
        describe(ui, theme, consent, language);
        step = answer(ui, theme, consent);
    });

    step
}

fn describe(ui: &mut Ui, theme: &Theme, consent: &Consent, language: Language) {
    let manifest = consent.manifest();
    ui.label(text::title(theme, manifest.name.get(language), theme.text_section));
    ui.label(text::note(theme, format!("{} · {}", manifest.version, manifest.id)));

    match &consent.offer {
        Offer::Install(candidate) => {
            relation(ui, theme, candidate.relation());
            parts::block(ui, theme, &t!("plugins.source"), text::row_title(theme, candidate.source().to_string()));

            // For a new plugin all hosts are new, and saying so would only repeat the list.
            if is_known(candidate.relation()) {
                new_sites(ui, theme, candidate.new_hosts());
            }
        }
        Offer::Update { new_hosts, is_same_version, .. } => {
            if *is_same_version {
                ui.label(text::error(theme, t!("plugins.same_version_other_code")));
            }

            new_sites(ui, theme, new_hosts);
        }
    }

    parts::additions(ui, theme, manifest, language);
    parts::sites(ui, theme, manifest, &manifest.hosts);
    parts::block(ui, theme, &t!("plugins.video"), text::note(theme, t!("plugins.video_anywhere")));
    parts::warnings(ui, theme, manifest);
}

fn new_sites(ui: &mut Ui, theme: &Theme, hosts: &[HostPattern]) {
    if hosts.is_empty() {
        return;
    }

    parts::block(ui, theme, &t!("plugins.new_sites"), text::error(theme, parts::host_names(hosts)));
}

/// Whether the plugin goes on as the installed one.
fn is_known(relation: &Relation) -> bool {
    matches!(relation, Relation::Update { .. } | Relation::Downgrade { .. } | Relation::SameVersion)
}

/// What the installation does to the plugin with the same id.
fn relation(ui: &mut Ui, theme: &Theme, relation: &Relation) {
    #[expect(clippy::match_same_arms, reason = "a wildcard cannot be joined with a variant that has a name")]
    let line = match relation {
        Relation::New => return,
        Relation::Update { from } => text::note(theme, t!("plugins.updates_from", version = from)),
        Relation::Downgrade { from } => text::error(theme, t!("plugins.downgrades_from", version = from)),
        Relation::SameVersion => text::note(theme, t!("plugins.same_version")),
        Relation::OtherSource { from } => text::error(theme, t!("plugins.other_source", source = from)),
        _ => return,
    };

    ui.label(line);
}

fn answer(ui: &mut Ui, theme: &Theme, consent: &mut Consent) -> Option<Step> {
    if consent.asks_about_data() {
        let hint = t!("plugins.keep_data_hint");
        toggle_row(ui, theme, &t!("plugins.keep_data"), Some(&hint), &mut consent.is_data_kept);
    }

    let accept = match &consent.offer {
        Offer::Install(_) => t!("plugins.install"),
        Offer::Update { .. } => t!("plugins.update"),
    };

    let is_accepted = parts::button(ui, theme, ICON_DOWNLOAD, &accept, true);
    let is_cancelled = parts::button(ui, theme, ICON_CLOSE, &t!("plugins.cancel"), false);

    if is_accepted {
        return Some(Step::Accept);
    }

    is_cancelled.then_some(Step::Back)
}
