//! Text styles: every label picks one of these instead of a size and a color.

use egui::{Color32, RichText};

use crate::theme::Theme;

/// Heading in the title face: movie names, page, drawer and section titles.
#[must_use]
pub(crate) fn title(theme: &Theme, text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(theme.title_font(size)).color(theme.title)
}

/// Text in the UI face at a size and color the call site owns.
#[must_use]
pub(crate) fn plain(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).size(size).color(color)
}

/// Secondary detail under a title: dates, places, counts, hints.
#[must_use]
pub(crate) fn note(theme: &Theme, text: impl Into<String>) -> RichText {
    plain(text, theme.text_small, theme.muted)
}

/// The smallest muted line, under a note.
#[must_use]
pub(crate) fn caption(theme: &Theme, text: impl Into<String>) -> RichText {
    plain(text, theme.text_caption, theme.muted)
}

/// A field or group label above its control.
#[must_use]
pub(crate) fn field_label(theme: &Theme, text: impl Into<String>) -> RichText {
    plain(text, theme.text_small, theme.muted_bright)
}

/// A failure reported in place.
#[must_use]
pub(crate) fn error(theme: &Theme, text: impl Into<String>) -> RichText {
    plain(text, theme.text_small, theme.err)
}

/// A check that passed.
#[must_use]
pub(crate) fn success(theme: &Theme, text: impl Into<String>) -> RichText {
    plain(text, theme.text_small, theme.ok)
}

/// A row's main line: a file, a trailer, a setting.
#[must_use]
pub(crate) fn row_title(theme: &Theme, text: impl Into<String>) -> RichText {
    plain(text, theme.text_body, theme.title)
}
