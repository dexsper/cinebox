//! "My lists": the user's status lists and liked titles, filterable by section.

use cinebox_core::{LibraryList, ListStatus, Section};
use egui::Ui;
use rust_i18n::t;

use super::paged;
use crate::app::nav::NavAction;
use crate::services::Services;
use crate::theme::Theme;
use crate::widgets::button::{self, Opts};
use crate::widgets::chips;
use crate::widgets::heading;
use crate::widgets::{self, lists, scroll};

pub(crate) struct LibraryScreen {
    list: LibraryList,
    section: Option<Section>,
    is_scroll_reset: bool,
}

/// A chip picked in [`section_tabs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectionPick {
    All,
    One(Section),
}

impl Default for LibraryScreen {
    fn default() -> Self {
        Self { list: LibraryList::Status(ListStatus::Watching), section: None, is_scroll_reset: false }
    }
}

impl LibraryScreen {
    pub(crate) fn seed(&mut self, list: LibraryList) {
        self.list = list;
        self.is_scroll_reset = true;
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme) -> Option<NavAction> {
        let is_scroll_reset = std::mem::take(&mut self.is_scroll_reset);
        let mut action = None;

        scroll::page(ui, "library-page", is_scroll_reset, |ui| {
            heading::page(ui, theme, t!("library.title").as_ref());

            if let Some(list) = list_tabs(ui, svc, theme, self.list, self.section) {
                self.list = list;
            }

            ui.add_space(6.0);

            match section_tabs(ui, theme, self.section) {
                Some(SectionPick::All) => self.section = None,
                Some(SectionPick::One(section)) => self.section = Some(section),
                None => {}
            }

            ui.add_space(12.0);

            let entries = svc.library.list(self.list, self.section);
            if entries.is_empty() {
                empty_state(ui, theme);
                return;
            }

            action = paged::tile_grid(ui, svc, theme, entries.iter().map(|entry| &entry.item));
        });

        action
    }
}

fn list_tabs(
    ui: &mut Ui,
    svc: &Services,
    theme: &Theme,
    current: LibraryList,
    section: Option<Section>,
) -> Option<LibraryList> {
    let mut picked = None;
    chips::row(ui, |ui| {
        for list in LibraryList::ALL {
            let icon = lists::list_icon(list);
            let count = svc.library.count(list, section);
            let label = format!("{} {count}", crate::i18n::library_list_label(list));
            let pad_y = button::icon_label_pad_y(ui, theme, icon, button::CHIP_H);
            let opts = Opts::chip(list == current).pad_y(pad_y);

            if button::icon_label(ui, theme, icon, &label, opts) {
                picked = Some(list);
            }
        }
    });

    picked
}

fn section_tabs(ui: &mut Ui, theme: &Theme, current: Option<Section>) -> Option<SectionPick> {
    let mut picked = None;
    chips::row(ui, |ui| {
        if chips::chip(ui, theme, t!("library.all").as_ref(), current.is_none()) {
            picked = Some(SectionPick::All);
        }

        for section in Section::ALL {
            let label = crate::i18n::section_title(section);
            if chips::chip(ui, theme, label.as_ref(), current == Some(section)) {
                picked = Some(SectionPick::One(section));
            }
        }
    });

    picked
}

fn empty_state(ui: &mut Ui, theme: &Theme) {
    let hint = t!("library.empty_hint");
    widgets::empty_page(ui, theme, t!("catalog.empty").as_ref(), Some(hint.as_ref()));
}
