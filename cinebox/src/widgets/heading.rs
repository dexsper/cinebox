//! Headings that open a page, a drawer or a section of a page, with the room
//! around them.

use egui::Ui;

use crate::theme::Theme;
use crate::widgets::text;

/// Above a browse page's title.
pub(crate) const PAGE_TOP: f32 = 8.0;
const PAGE_BOTTOM: f32 = 10.0;
/// Between a section's heading and what ends above it.
const SECTION_TOP: f32 = 12.0;

/// A browse page's title, as Library, a section or a category opens.
pub(crate) fn page(ui: &mut Ui, theme: &Theme, title: &str) {
    ui.add_space(PAGE_TOP);
    ui.label(text::title(theme, title, theme.text_heading));
    ui.add_space(PAGE_BOTTOM);
}

/// A side drawer's or the settings page's title.
pub(crate) fn drawer(ui: &mut Ui, theme: &Theme, title: &str) {
    ui.label(text::title(theme, title, theme.text_display));
}

/// A title's names beside its poster: the head line (year, kind) over the title.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Names<'a> {
    /// Nothing is drawn for it when empty.
    pub head: &'a str,
    pub title: &'a str,
    pub head_size: f32,
    pub title_size: f32,
    /// Between the head line and the title.
    pub gap: f32,
}

/// The usual room between a head line and its title.
pub(crate) const NAMES_GAP: f32 = 4.0;

pub(crate) fn names(ui: &mut Ui, theme: &Theme, names: &Names<'_>) {
    if !names.head.is_empty() {
        ui.label(text::plain(names.head, names.head_size, theme.title));
        ui.add_space(names.gap);
    }

    ui.label(text::title(theme, names.title, names.title_size));
}

/// A section of a details page, such as the cast or the credits.
pub(crate) fn section(ui: &mut Ui, theme: &Theme, title: &str) {
    ui.add_space(SECTION_TOP);
    ui.label(text::title(theme, title, theme.text_section));
}
