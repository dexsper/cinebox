//! Section hub: themed shelves for movies, cartoons, TV, or anime, plus shortcuts to its Discover grid.

use std::collections::HashMap;

use cinebox_core::Section;
use cinebox_tmdb::{ShelfRow, genres_for};
use egui::Ui;

use super::discover::{DiscoverEntry, DiscoverFilters, strip};
use super::gate;
use super::shelf::{Shelf, shelf};
use super::swr::{Cached, Swr};
use crate::app::nav::NavAction;
use crate::i18n::errors::UserError;
use crate::services::Services;
use crate::services::jobs;
use crate::theme::Theme;
use crate::widgets::button::{self, Opts};
use crate::widgets::filters::Status;
use crate::widgets::heading;
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::{self, scroll};

type SectionCache = Cached<Vec<ShelfRow>, (Vec<ShelfRow>, bool)>;

#[derive(Default)]
pub(crate) struct SectionScreen {
    caches: HashMap<Section, SectionCache>,
}

impl SectionScreen {
    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme, section: Section) -> Option<NavAction> {
        if let Some(problem) = gate::tmdb_key_problem(&svc.settings) {
            return gate::tmdb_key(ui, theme, problem);
        }

        let cache = self.caches.entry(section).or_default();
        cache.sync_lang(svc.settings.general.language);

        let language = svc.settings.general.language.tmdb_code();
        let history = svc.watch_saves.clone();
        let hydrated = cache.hydrate(jobs::cached_section(svc.db.clone(), language, section, history));
        if !hydrated {
            widgets::page_spinner(ui, theme);
            return None;
        }

        let fresh = cache.disk.as_ref().is_some_and(|(_, fresh)| *fresh);
        let tmdb = svc.tmdb_ctx();
        let store = svc.db.clone();
        let saves = &svc.watch_saves;
        let outcome = cache.resolve(fresh, || jobs::load_section(tmdb, section, store, saves.clone()));

        let rows = match outcome.view {
            Swr::Live => match cache.bind.read() {
                Some(Ok(rows)) => Some(rows.as_slice()),
                _ => None,
            },
            Swr::Disk => cache.disk.as_ref().map(|(rows, _)| rows.as_slice()),
            Swr::Failed => {
                let error = UserError::from_read(cache.bind.read().as_ref());
                let choice = error_page(ui, theme, &error);
                if choice == Some(ErrorChoice::Retry) {
                    cache.retry();
                }
                return choice.and_then(ErrorChoice::nav);
            }
            Swr::Pending => {
                widgets::page_spinner(ui, theme);
                return None;
            }
        };

        let mut action = None;
        scroll::vertical(ui, ("section-page", section.as_key()), |ui| {
            action = header(ui, section, theme);

            for row in rows.unwrap_or_default() {
                if !row.id.is_remote() && row.items.is_empty() {
                    continue;
                }

                let section_shelf = Shelf { id: row.id, items: &row.items, error: row.error.as_deref() };
                let nav = shelf(ui, &section_shelf, svc, theme);
                if nav.is_some() {
                    action = nav;
                }
            }
        });

        action
    }
}

impl super::LiveTmdb for SectionScreen {
    fn forget_live(&mut self) {
        self.caches.clear();
    }
}

fn header(ui: &mut Ui, section: Section, theme: &Theme) -> Option<NavAction> {
    let mut action = None;
    let kind = section.primary_kind();

    heading::page(ui, theme, crate::i18n::section_title(section).as_ref());

    strip::show(ui, theme, ("section-genres", section.as_key()), |ui| {
        if let Some(sort) = strip::sort_box(ui, theme, kind, None) {
            let filters = DiscoverFilters { sort, ..DiscoverFilters::new(kind) };
            action = Some(NavAction::OpenDiscover { section, filters, entry: DiscoverEntry::Titles });
        }

        if strip::filters_button(ui, theme, Status::default()).clicked() {
            let filters = DiscoverFilters::new(kind);
            action = Some(NavAction::OpenDiscover { section, filters, entry: DiscoverEntry::Filters });
        }

        ui.separator();

        for genre in genres_for(kind) {
            let name = crate::i18n::genre_name(*genre);
            if button::label(ui, theme, name.as_ref(), Opts::chip(false)) {
                let filters = DiscoverFilters::with_genre(kind, *genre);
                action = Some(NavAction::OpenDiscover { section, filters, entry: DiscoverEntry::Titles });
            }
        }
    });

    action
}
