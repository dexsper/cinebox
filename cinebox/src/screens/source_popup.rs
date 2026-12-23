//! Asks where to watch a title: the torrents or a source of a plugin.

mod checks;
mod view;

use std::sync::Arc;

use cinebox_core::MediaDetails;
use cinebox_plugins::{FoundTitle, SourceId, Title};
use egui::{Context, Id, Margin, Modal, Vec2};
use egui_async::Bind;
use rust_i18n::t;
use tracing::warn;

use self::checks::{CheckStatus, SourceCheck};
use self::view::{PopupView, Preferred, RowPick, rows};
use crate::app::nav::SettingsPage;
use crate::platform;
use crate::services::Services;
use crate::services::jobs::{self, JobError};
use crate::services::plugins::{Plugins, SourceEntry};
use crate::theme::Theme;
use crate::widgets::dialog;

// Around the rows on a phone, where they fill the screen.
const COMPACT_PAD: i8 = 16;

/// A source that has the title.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PickedSource {
    pub entry: SourceEntry,
    pub found: FoundTitle,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SourcePick {
    Torrents,
    Plugin(Box<PickedSource>),
    Settings(SettingsPage),
}

#[derive(Debug)]
pub(crate) struct SourcePopup {
    question: Option<Question>,
    forgetting: Bind<(), JobError>,
}

#[derive(Debug)]
struct Question {
    title: Title,
    card: String,
    checks: Vec<SourceCheck>,
    last_source: Bind<Option<SourceId>, JobError>,
    previous: PreviousChoice,
}

// The row chosen for the title before. It takes the focus once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PreviousChoice {
    Unknown,
    Torrents,
    Source(usize),
    Focused,
}

struct Panel {
    size: Vec2,
    margin: Margin,
    radius: f32,
}

struct Shown {
    row: Option<RowPick>,
    is_dismissed: bool,
}

impl Default for SourcePopup {
    fn default() -> Self {
        Self { question: None, forgetting: Bind::new(true) }
    }
}

impl SourcePopup {
    /// Open, with no source to ask.
    #[cfg(test)]
    pub(crate) fn test_open() -> Self {
        Self { question: Some(tests::question_with(Vec::new())), ..Self::default() }
    }

    /// Asks every source about the title. Stays closed when there is none.
    pub(crate) fn open(&mut self, svc: &Services, details: &MediaDetails) {
        self.close();

        let Some(registry) = svc.plugins.registry() else { return };

        let entries = svc.plugins.sources();
        if entries.is_empty() {
            return;
        }

        let title = jobs::source_title(details);
        let ask = |entry| SourceCheck::new(Arc::clone(registry), entry, title.clone());
        let checks: Vec<SourceCheck> = entries.into_iter().map(ask).collect();

        let card = jobs::card_key(details.kind, details.id);
        let mut last_source = Bind::new(true);
        last_source.set_abort(true);
        last_source.request(jobs::last_source(Arc::clone(registry), card.clone()));

        self.question = Some(Question { title, card, checks, last_source, previous: PreviousChoice::Unknown });
    }

    #[cfg(test)]
    pub(crate) fn is_open(&self) -> bool {
        self.question.is_some()
    }

    /// Cancels what is still being asked. `true` when the popup was open.
    pub(crate) fn close(&mut self) -> bool {
        let Some(mut question) = self.question.take() else { return false };

        question.abort();

        true
    }

    pub(crate) fn show(&mut self, ctx: &Context, svc: &Services, theme: &Theme) -> Option<SourcePick> {
        if let Some(Err(error)) = self.forgetting.take() {
            warn!(%error, "failed to forget the source of a title");
        }

        let question = self.question.as_mut()?;

        if question.is_lost(&svc.plugins) {
            self.close();
            return None;
        }

        question.poll();

        if question.is_waiting() {
            ctx.request_repaint();
        }

        let is_parser_ready = !svc.settings.parser.url.trim().is_empty();
        let preferred = question.take_preferred();
        let shown = popup(ctx, theme, PopupView { checks: &question.checks, is_parser_ready, preferred });
        if shown.is_dismissed {
            self.close();
            return None;
        }

        let row = shown.row?;
        question.retry(row, &svc.plugins);

        let pick = question.pick(row, is_parser_ready)?;
        if pick == SourcePick::Torrents {
            self.forget_source(&svc.plugins);
        }

        self.close();

        Some(pick)
    }

    // Without a source the popup focuses the torrents the next time.
    fn forget_source(&mut self, plugins: &Plugins) {
        let Some(question) = &self.question else { return };

        let Some(registry) = plugins.registry() else { return };

        self.forgetting.refresh(jobs::forget_last_source(Arc::clone(registry), question.card.clone()));
    }
}

impl Question {
    fn poll(&mut self) {
        for check in &mut self.checks {
            check.poll();
        }

        let Some(answer) = self.last_source.take() else { return };

        let last_source = answer.unwrap_or_else(|error| {
            warn!(%error, "cannot read the source chosen before");
            None
        });

        self.previous = self.previous_choice(last_source.as_ref());
    }

    fn previous_choice(&self, last_source: Option<&SourceId>) -> PreviousChoice {
        let Some(source) = last_source else { return PreviousChoice::Torrents };

        let row = self.checks.iter().position(|check| check.entry.id == *source);

        row.map_or(PreviousChoice::Torrents, PreviousChoice::Source)
    }

    // A plugin that stopped after an error keeps its rows, which tell what failed.
    fn is_lost(&self, plugins: &Plugins) -> bool {
        !self.checks.iter().any(|check| plugins.has_source(&check.entry.id))
    }

    fn is_waiting(&mut self) -> bool {
        let is_checking = self.checks.iter().any(|check| check.status == CheckStatus::Checking);

        is_checking || self.last_source.is_pending()
    }

    // `None` until the row is known, and again once it was told.
    fn take_preferred(&mut self) -> Option<Preferred> {
        let preferred = match self.previous {
            PreviousChoice::Unknown | PreviousChoice::Focused => return None,
            PreviousChoice::Torrents => Preferred::Torrents,
            PreviousChoice::Source(index) => self.preferred_source(index)?,
        };

        self.previous = PreviousChoice::Focused;

        Some(preferred)
    }

    // A missing or failed source leaves the focus to the torrents.
    fn preferred_source(&self, index: usize) -> Option<Preferred> {
        match self.checks.get(index)?.status {
            // A late answer would pull the focus from where the user moved it.
            CheckStatus::Checking | CheckStatus::Found(_) => Some(Preferred::Source(index)),
            CheckStatus::Missing | CheckStatus::Failed(_) => Some(Preferred::Torrents),
        }
    }

    fn retry(&mut self, row: RowPick, plugins: &Plugins) {
        let RowPick::Source(index) = row else { return };

        let Some(registry) = plugins.registry() else { return };

        let Some(check) = self.checks.get_mut(index) else { return };

        if check.can_retry() {
            check.ask(Arc::clone(registry), self.title.clone());
        }
    }

    // `None` for a source that is not known to have the title.
    fn pick(&self, row: RowPick, is_parser_ready: bool) -> Option<SourcePick> {
        match row {
            RowPick::Torrents if is_parser_ready => Some(SourcePick::Torrents),
            RowPick::Torrents => Some(SourcePick::Settings(SettingsPage::Parser)),
            RowPick::Source(index) => self.picked_source(index),
        }
    }

    fn picked_source(&self, index: usize) -> Option<SourcePick> {
        let check = self.checks.get(index)?;

        match &check.status {
            CheckStatus::Found(found) => {
                let picked = PickedSource { entry: check.entry.clone(), found: found.clone() };

                Some(SourcePick::Plugin(Box::new(picked)))
            }
            CheckStatus::Failed(error) => error.fix.map(SourcePick::Settings),
            CheckStatus::Checking | CheckStatus::Missing => None,
        }
    }

    fn abort(&mut self) {
        self.last_source.abort();

        for check in &mut self.checks {
            check.abort();
        }
    }
}

impl Panel {
    // On a phone the whole screen, clear of the system bars and the cutout.
    fn new(ctx: &Context, theme: &Theme) -> Self {
        let screen = ctx.content_rect().size();

        if platform::compact(ctx).is_none() {
            let margin = Margin::same(dialog::MARGIN);
            return Self { size: dialog::size(screen), margin, radius: theme.radius_dialog };
        }

        let margin = platform::edge_inset(ctx) + COMPACT_PAD;

        Self { size: screen - margin.sum(), margin, radius: 0.0 }
    }
}

fn popup(ctx: &Context, theme: &Theme, view: PopupView<'_>) -> Shown {
    let Panel { size, margin, radius } = Panel::new(ctx, theme);
    let frame = dialog::frame(theme, margin, radius);
    let modal = Modal::new(Id::new("media-sources")).backdrop_color(theme.overlay).frame(frame);
    let shown = modal.show(ctx, |ui| {
        ui.set_min_size(size);
        ui.set_max_size(size);
        dialog::heading(ui, theme, t!("sources.title").as_ref());

        rows(ui, theme, view)
    });

    // Not `should_close`: Escape is the app's Back, which closes this itself.
    Shown { row: shown.inner, is_dismissed: shown.backdrop_response.clicked() }
}

#[cfg(test)]
mod tests {
    use cinebox_core::Store;

    use super::checks::{test_check, test_found};
    use super::*;
    use crate::i18n::errors::UserError;
    use crate::services::db_block_on;
    use crate::services::plugins::tests::TestPlugin;

    pub(super) fn question_with(checks: Vec<SourceCheck>) -> Question {
        Question {
            title: test_found().title,
            card: String::from("movie:603"),
            checks,
            last_source: Bind::new(true),
            previous: PreviousChoice::Unknown,
        }
    }

    #[test]
    fn torrents_open_when_a_parser_is_set() {
        let question = question_with(Vec::new());

        let pick = question.pick(RowPick::Torrents, true);

        assert_eq!(pick, Some(SourcePick::Torrents));
    }

    #[test]
    fn torrents_lead_to_the_settings_without_a_parser() {
        let question = question_with(Vec::new());

        let pick = question.pick(RowPick::Torrents, false);

        assert_eq!(pick, Some(SourcePick::Settings(SettingsPage::Parser)));
    }

    #[test]
    fn a_source_with_the_title_is_picked() {
        let check = test_check("hd", CheckStatus::Found(test_found()));
        let expected = PickedSource { entry: check.entry.clone(), found: test_found() };
        let question = question_with(vec![check]);

        let pick = question.pick(RowPick::Source(0), true);

        assert_eq!(pick, Some(SourcePick::Plugin(Box::new(expected))));
    }

    #[test]
    fn a_source_that_is_checking_cannot_be_picked() {
        let question = question_with(vec![test_check("hd", CheckStatus::Checking)]);

        let pick = question.pick(RowPick::Source(0), true);

        assert_eq!(pick, None);
    }

    #[test]
    fn a_source_without_the_title_cannot_be_picked() {
        let question = question_with(vec![test_check("hd", CheckStatus::Missing)]);

        let pick = question.pick(RowPick::Source(0), true);

        assert_eq!(pick, None);
    }

    #[test]
    fn a_source_that_failed_cannot_be_picked() {
        let failed = CheckStatus::Failed(UserError::new("no answer"));
        let question = question_with(vec![test_check("hd", failed)]);

        let pick = question.pick(RowPick::Source(0), true);

        assert_eq!(pick, None);
    }

    #[test]
    fn a_source_that_needs_a_login_leads_to_the_settings() {
        let failed = CheckStatus::Failed(UserError::new("no login").fix(SettingsPage::Plugins));
        let question = question_with(vec![test_check("hd", failed)]);

        let pick = question.pick(RowPick::Source(0), true);

        assert_eq!(pick, Some(SourcePick::Settings(SettingsPage::Plugins)));
    }

    #[test]
    fn a_source_that_failed_is_asked_again() {
        let installed = TestPlugin::new("retry");
        let failed = CheckStatus::Failed(UserError::new("no answer"));
        let mut question = question_with(vec![test_check("hd", failed)]);

        question.retry(RowPick::Source(0), &installed.plugins);

        assert_eq!(question.checks[0].status, CheckStatus::Checking);
        assert!(question.is_waiting());
    }

    #[test]
    fn a_source_that_answered_is_not_asked_again() {
        let installed = TestPlugin::new("no-retry");
        let mut question = question_with(vec![test_check("hd", CheckStatus::Missing)]);

        question.retry(RowPick::Source(0), &installed.plugins);

        assert_eq!(question.checks[0].status, CheckStatus::Missing);
    }

    #[test]
    fn focus_waits_until_the_previous_choice_is_read() {
        let found = test_check("hd", CheckStatus::Found(test_found()));
        let mut question = question_with(vec![found]);

        question.poll();

        assert_eq!(question.take_preferred(), None);
    }

    #[test]
    fn focus_goes_to_torrents_without_a_previous_choice() {
        let mut question = question_with(vec![test_check("hd", CheckStatus::Checking)]);
        question.last_source.fill(Ok(None));

        question.poll();

        assert_eq!(question.take_preferred(), Some(Preferred::Torrents));
    }

    #[test]
    fn focus_goes_to_torrents_when_the_previous_source_is_gone() {
        let gone = test_check("sd", CheckStatus::Missing).entry.id;
        let found = test_check("hd", CheckStatus::Found(test_found()));
        let mut question = question_with(vec![found]);
        question.last_source.fill(Ok(Some(gone)));

        question.poll();

        assert_eq!(question.take_preferred(), Some(Preferred::Torrents));
    }

    #[test]
    fn focus_goes_to_the_previous_source_while_it_is_checking() {
        let check = test_check("hd", CheckStatus::Checking);
        let previous = check.entry.id.clone();
        let mut question = question_with(vec![check]);
        question.last_source.fill(Ok(Some(previous)));

        question.poll();

        assert_eq!(question.take_preferred(), Some(Preferred::Source(0)));
    }

    #[test]
    fn focus_goes_to_the_previous_source_that_has_the_title() {
        let checking = test_check("sd", CheckStatus::Checking);
        let found = test_check("hd", CheckStatus::Found(test_found()));
        let mut question = question_with(vec![checking, found]);
        question.previous = PreviousChoice::Source(1);

        let preferred = question.take_preferred();

        assert_eq!(preferred, Some(Preferred::Source(1)));
    }

    #[test]
    fn focus_goes_to_torrents_when_the_previous_source_has_no_title() {
        let mut question = question_with(vec![test_check("hd", CheckStatus::Missing)]);
        question.previous = PreviousChoice::Source(0);

        let preferred = question.take_preferred();

        assert_eq!(preferred, Some(Preferred::Torrents));
    }

    #[test]
    fn focus_is_given_once() {
        let mut question = question_with(Vec::new());
        question.previous = PreviousChoice::Torrents;

        let first = question.take_preferred();
        let second = question.take_preferred();

        assert_eq!(first, Some(Preferred::Torrents));
        assert_eq!(second, None);
    }

    #[test]
    fn waits_while_a_source_is_checking() {
        let mut question = question_with(vec![test_check("hd", CheckStatus::Checking)]);

        let is_waiting = question.is_waiting();

        assert!(is_waiting);
    }

    #[test]
    fn waits_for_nothing_when_every_source_said_no() {
        let mut question = question_with(vec![test_check("hd", CheckStatus::Missing)]);

        let is_waiting = question.is_waiting();

        assert!(!is_waiting);
    }

    #[test]
    fn closing_says_whether_the_popup_was_open() {
        let mut popup = SourcePopup::test_open();

        let was_open = popup.close();
        let is_still_open = popup.close();

        assert!(was_open);
        assert!(!is_still_open);
    }

    #[test]
    fn a_plugin_that_crashed_keeps_its_row() {
        let installed = TestPlugin::new("popup");
        installed.run_out_of_memory();
        let question = question_with(vec![test_check("hd", CheckStatus::Checking)]);

        let is_lost = question.is_lost(&installed.plugins);

        assert!(!is_lost);
    }

    #[test]
    fn closes_when_no_source_is_left() {
        let db = db_block_on(Store::memory()).unwrap();
        let svc = Services::test_with_db(Arc::new(db));
        let check = test_check("hd", CheckStatus::Found(test_found()));
        let mut popup = SourcePopup { question: Some(question_with(vec![check])), ..SourcePopup::default() };

        let pick = popup.show(&Context::default(), &svc, &Theme::dark());

        assert_eq!(pick, None);
        assert!(!popup.is_open());
    }
}
