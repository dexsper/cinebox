//! The rows of the popup: the torrents first, where the title may have them, then every source with the state of its
//! check.

use std::borrow::Cow;
use std::sync::Arc;

use egui::{
    Color32, CursorIcon, Galley, Id, Rect, Response, Sense, Spinner, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use rust_i18n::t;

use super::checks::{CheckStatus, SourceCheck};
use crate::app::nav::SettingsPage;
use crate::i18n::errors::UserError;
use crate::theme::Theme;
use crate::widgets::media_row::MARGIN;
use crate::widgets::page_state::fix_label;
use crate::widgets::poster::{self, Wrap};
use crate::widgets::{button, focus, scroll};

const GAP: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RowPick {
    Torrents,
    Source(usize),
}

/// The row that gets the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Preferred {
    Torrents,
    Source(usize),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PopupView<'a> {
    pub checks: &'a [SourceCheck],

    /// Whether there is a row for them.
    pub has_torrents: bool,

    pub is_parser_ready: bool,

    /// `Some` only in the frame that gives the focus, or the D-pad could not leave the row.
    pub preferred: Option<Preferred>,
}

struct Row<'a> {
    id: Id,

    title: &'a str,

    note: Option<Cow<'a, str>>,

    /// `None` for the torrents, which are not checked.
    status: Option<&'a CheckStatus>,

    /// Width kept for the status at the right edge.
    status_room: f32,
}

impl<'a> Row<'a> {
    fn from_check(check: &'a SourceCheck, id: Id, status_room: f32) -> Self {
        let entry = &check.entry;
        let has_own_title = entry.title != entry.plugin_name;
        let plugin_name = has_own_title.then_some(Cow::Borrowed(entry.plugin_name.as_str()));
        let note = check.status.failure().map_or(plugin_name, |error| Some(Cow::Owned(error.summary())));

        Self { id, title: &entry.title, note, status: Some(&check.status), status_room }
    }

    fn is_pickable(&self) -> bool {
        match self.status {
            None | Some(CheckStatus::Found(_) | CheckStatus::Failed(_)) => true,
            Some(CheckStatus::Checking | CheckStatus::Missing) => false,
        }
    }

    fn show(&self, ui: &mut Ui, theme: &Theme) -> Response {
        let size = vec2(ui.available_width(), row_height(ui, theme));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut response = button::click_rect(ui, self.id, rect);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, self.is_pickable(), self.title));

        let fill = button::row_fill(theme, &response, button::RowFills { idle: theme.panel, selected: None });
        ui.painter().rect_filled(rect, theme.rounding(theme.radius_card), fill);

        let inner = rect.shrink(MARGIN);
        self.paint_status(ui, theme, inner);

        let title = self.paint_names(ui, theme, inner);
        if title.elided {
            response = response.on_hover_text(self.title);
        }

        if let Some(error) = self.failure() {
            response = response.on_hover_text(error.summary());
        }

        if self.is_pickable() {
            return response;
        }

        response.on_hover_cursor(CursorIcon::Default)
    }

    fn failure(&self) -> Option<&UserError> {
        self.status.and_then(CheckStatus::failure)
    }

    // Returns the title as it was painted.
    fn paint_names(&self, ui: &Ui, theme: &Theme, inner: Rect) -> Arc<Galley> {
        let color = if self.is_pickable() { theme.title } else { theme.muted };
        let width = (inner.width() - self.status_room).max(1.0);
        let title_wrap = Wrap { color, font_size: theme.text_section, width, max_rows: 1 };
        let note_color = if self.failure().is_some() { theme.err } else { theme.muted };
        let note_wrap = Wrap { color: note_color, font_size: theme.text_small, ..title_wrap };

        let title = poster::wrap_lines(ui, theme, self.title, title_wrap);
        let note = self.note.as_deref().map(|note| poster::wrap_lines(ui, theme, note, note_wrap));

        let title_h = title.size().y;
        let note_h = note.as_ref().map_or(0.0, |note| note.size().y);
        let top = inner.center().y - f32::midpoint(title_h, note_h);
        ui.painter().galley(pos2(inner.left(), top), Arc::clone(&title), color);

        if let Some(note) = note {
            ui.painter().galley(pos2(inner.left(), top + title_h), note, note_color);
        }

        title
    }

    fn paint_status(&self, ui: &Ui, theme: &Theme, inner: Rect) {
        let Some(status) = self.status else { return };

        let label = status_galley(ui, theme, &status_label(status));
        let left = inner.right() - label.size().x;
        let top = inner.center().y - label.size().y * 0.5;
        ui.painter().galley(pos2(left, top), label, status_color(theme, status));

        if !matches!(status, CheckStatus::Checking) {
            return;
        }

        let side = theme.text_icon;
        let center_x = left - GAP - side * 0.5;
        let center = pos2(center_x, inner.center().y);
        Spinner::new().color(theme.muted).paint_at(ui, Rect::from_center_size(center, Vec2::splat(side)));
    }
}

fn row_height(ui: &Ui, theme: &Theme) -> f32 {
    let title_font = theme.ui_font(theme.text_section);
    let note_font = theme.ui_font(theme.text_small);
    let text_h = ui.ctx().fonts_mut(|fonts| fonts.row_height(&title_font) + fonts.row_height(&note_font));

    text_h + 2.0 * MARGIN
}

fn status_label(status: &CheckStatus) -> Cow<'static, str> {
    match status {
        CheckStatus::Checking => t!("sources.checking"),
        CheckStatus::Found(_) => t!("sources.found"),
        CheckStatus::Missing => t!("sources.not_found"),
        CheckStatus::Failed(error) => error.fix.map_or_else(|| t!("common.retry"), |page| fix_label(page).into()),
    }
}

fn status_color(theme: &Theme, status: &CheckStatus) -> Color32 {
    match status {
        CheckStatus::Found(_) => theme.ok,
        CheckStatus::Checking | CheckStatus::Missing => theme.muted,
        CheckStatus::Failed(_) => theme.title,
    }
}

fn status_galley(ui: &Ui, theme: &Theme, label: &str) -> Arc<Galley> {
    ui.painter().layout_no_wrap(label.to_owned(), theme.ui_font(theme.text_small), Color32::PLACEHOLDER)
}

// Room for any state, so that a title is cut the same before and after the answer.
fn widest_status(ui: &Ui, theme: &Theme) -> f32 {
    let answers = [t!("sources.checking"), t!("sources.found"), t!("sources.not_found")];
    let ways_out = [t!("common.retry"), fix_label(SettingsPage::Plugins).into()];
    let labels = answers.into_iter().chain(ways_out);
    let widths = labels.map(|label| status_galley(ui, theme, &label).size().x);
    let widest = widths.fold(0.0, f32::max);

    widest + theme.text_icon + 2.0 * GAP
}

fn torrents_row(ui: &mut Ui, theme: &Theme, is_parser_ready: bool) -> Response {
    let title = t!("sources.torrents");
    let set_up = t!("sources.set_up_parser");
    let note = (!is_parser_ready).then_some(set_up);
    let row = Row { id: ui.id().with("torrents"), title: &title, note, status: None, status_room: 0.0 };

    row.show(ui, theme)
}

/// The row picked this frame.
pub(super) fn rows(ui: &mut Ui, theme: &Theme, view: PopupView<'_>) -> Option<RowPick> {
    let PopupView { checks, has_torrents, is_parser_ready, preferred } = view;
    let mut pick = None;

    scroll::vertical(ui, "source-popup", |ui| {
        ui.spacing_mut().item_spacing.y = GAP;

        if has_torrents {
            let torrents = torrents_row(ui, theme, is_parser_ready);
            if preferred == Some(Preferred::Torrents) {
                focus::enter_popup(&torrents);
            }

            if torrents.clicked() {
                pick = Some(RowPick::Torrents);
            }
        }

        let status_room = widest_status(ui, theme);
        for (index, check) in checks.iter().enumerate() {
            let id = ui.id().with(("source", &check.entry.id));
            let row = Row::from_check(check, id, status_room);
            let response = row.show(ui, theme);

            if preferred == Some(Preferred::Source(index)) {
                focus::enter_popup(&response);
            }

            if response.clicked() && row.is_pickable() {
                pick = Some(RowPick::Source(index));
            }
        }
    });

    pick
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(status: Option<&CheckStatus>) -> Row<'_> {
        Row { id: Id::NULL, title: "Source", note: None, status, status_room: 0.0 }
    }

    #[test]
    fn torrents_are_always_pickable() {
        let torrents = row(None);

        let is_pickable = torrents.is_pickable();

        assert!(is_pickable);
    }

    #[test]
    fn source_waits_for_its_check() {
        let checking = row(Some(&CheckStatus::Checking));

        let is_pickable = checking.is_pickable();

        assert!(!is_pickable);
    }

    #[test]
    fn failed_source_is_pickable() {
        let status = CheckStatus::Failed(UserError::new("no answer"));
        let failed = row(Some(&status));

        let is_pickable = failed.is_pickable();

        assert!(is_pickable);
    }

    #[test]
    fn a_failure_offers_another_try() {
        let _guard = crate::i18n::lock_locale();
        let failed = CheckStatus::Failed(UserError::new("no answer"));

        assert_eq!(status_label(&failed), t!("common.retry"));
    }

    #[test]
    fn a_failure_of_the_settings_offers_to_open_them() {
        let _guard = crate::i18n::lock_locale();
        let failed = CheckStatus::Failed(UserError::new("no login").fix(SettingsPage::Plugins));

        assert_eq!(status_label(&failed), t!("sources.plugin_settings"));
    }
}
