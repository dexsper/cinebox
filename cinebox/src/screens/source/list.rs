//! The releases a source has of the title.

use cinebox_plugins::Release;
use egui::{Frame, Id, Label, Margin, Response, Sense, Ui, WidgetInfo, WidgetType};
use rust_i18n::t;

use crate::i18n::errors::UserError;
use crate::platform::{self, Compact};
use crate::screens::torrents::{LIST_BOTTOM_PAD, NARROW_ROW_MARGIN, RING_INSET, hit_ring, name_galley, ring_inset};
use crate::theme::Theme;
use crate::widgets::lazy_rows::LazyRows;
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::{self, button, dialog, focus, scroll, text};

const ROW_GAP: f32 = 10.0;
const ROW_MARGIN: i8 = 16;
const CAPTION_GAP: f32 = 12.0;
const CAPTION_SIZE: f32 = 14.0;

#[derive(Debug)]
pub(super) enum Releases {
    Loading,
    Ready(Vec<Release>),

    /// The source does not have the title.
    Missing,

    Failed(UserError),
}

#[derive(Debug)]
pub(super) struct ReleaseView<'a> {
    pub source_title: &'a str,

    pub releases: &'a Releases,

    /// One per release.
    pub rows: &'a mut LazyRows,
}

struct ReadyReleases<'a> {
    releases: &'a [Release],
    rows: &'a mut LazyRows,
}

/// What the user did in the list this frame.
#[derive(Debug, Default)]
pub(super) struct ListOutcome {
    /// Index of the picked release.
    pub pick: Option<usize>,

    pub error_choice: Option<ErrorChoice>,
}

fn caption(release: &Release) -> Option<String> {
    match (&release.voice, &release.quality) {
        (Some(voice), Some(quality)) => Some(format!("{voice}  ·  {quality}")),
        (voice, quality) => voice.as_ref().or(quality.as_ref()).cloned(),
    }
}

fn release_row_id(ui: &Ui, release: &Release) -> Id {
    ui.id().with(("source-release", &release.id))
}

fn release_row(ui: &mut Ui, theme: &Theme, release: &Release) -> Response {
    let id = release_row_id(ui, release);
    let is_narrow = platform::compact(ui.ctx()) == Some(Compact::Narrow);
    let margin = if is_narrow { NARROW_ROW_MARGIN } else { ROW_MARGIN };
    let card = Frame::new().fill(theme.card).corner_radius(theme.rounding(theme.radius_card));

    let shown = card.inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let title = name_galley(ui, &release.title, theme);
        let is_cut = title.elided;

        // Painted and not a label, because the row itself carries the title for screen readers.
        let (rect, _) = ui.allocate_exact_size(title.size(), Sense::hover());
        ui.painter().galley(rect.min, title, theme.title);

        if let Some(caption) = caption(release) {
            ui.add_space(CAPTION_GAP);
            ui.add(Label::new(text::plain(caption, CAPTION_SIZE, theme.muted)).selectable(false));
        }

        is_cut
    });

    let rect = shown.response.rect;
    let response = button::click_rect(ui, id, rect);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &release.title));

    if focus::own_mark(&response) {
        hit_ring(ui, rect, theme);
    }

    if shown.inner {
        return response.on_hover_text(&release.title);
    }

    response
}

/// Index of the release picked this frame.
fn release_rows(ui: &mut Ui, theme: &Theme, ready: ReadyReleases<'_>) -> Option<usize> {
    let ReadyReleases { releases, rows } = ready;
    let ring_room = Margin { left: ring_inset(ui.ctx()), top: RING_INSET, ..Margin::ZERO };
    let mut pick = None;

    scroll::vertical(ui, "source-releases", |ui| {
        Frame::new().inner_margin(ring_room).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;

            let focused = ui.memory(egui::Memory::focused);
            let focused_row = |id| releases.iter().position(|release| release_row_id(ui, release) == id);
            let keep = focused.and_then(focused_row);

            rows.show(ui, releases.len(), keep, |ui, index| {
                if release_row(ui, theme, &releases[index]).clicked() {
                    pick = Some(index);
                }
            });
        });

        ui.add_space(LIST_BOTTOM_PAD);
    });

    pick
}

pub(super) fn release_list(ui: &mut Ui, theme: &Theme, view: ReleaseView<'_>) -> ListOutcome {
    let ReleaseView { source_title, releases, rows } = view;
    let mut outcome = ListOutcome::default();
    let heading_room = Margin { left: ring_inset(ui.ctx()), ..Margin::ZERO };

    Frame::new().inner_margin(heading_room).show(ui, |ui| dialog::heading(ui, theme, source_title));

    match releases {
        Releases::Loading => widgets::page_spinner(ui, theme),
        Releases::Failed(error) => outcome.error_choice = error_page(ui, theme, error),
        Releases::Missing => widgets::empty_page(ui, theme, t!("sources.no_title").as_ref(), None),
        Releases::Ready(releases) if releases.is_empty() => {
            widgets::empty_page(ui, theme, t!("sources.no_releases").as_ref(), None);
        }
        Releases::Ready(releases) => {
            outcome.pick = release_rows(ui, theme, ReadyReleases { releases, rows });
        }
    }

    outcome
}
