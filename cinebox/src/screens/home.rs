use std::error::Error;
use std::sync::Arc;

use cinebox_core::{HomeCatalog, HomeRow, HomeRowId, LibraryList, ListStatus, RECENT_ROW_LIMIT};
use cinebox_tmdb::ShelfId;
use egui::Ui;
use egui_async::Bind;
use tracing::warn;

use super::gate;
use super::shelf::{Shelf, shelf};
use crate::app::nav::NavAction;
use crate::i18n::errors::UserError;
use crate::services::Services;
use crate::services::jobs::{self, HomeOnDisk, JobError};
use crate::services::library::{Library, LibraryView};
use crate::theme::Theme;
use crate::title::TitleCard;
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::{self, scroll};

#[derive(Default)]
pub(crate) struct HomeScreen {
    cache: super::swr::Cached<HomeCatalog, HomeOnDisk>,
    mixed: MixedRows,
}

/// The rows where cards of plugins stand among the titles of TMDB.
#[derive(Default)]
struct MixedRows {
    watching: LibraryView<Vec<TitleCard>>,
    planned: LibraryView<Vec<TitleCard>>,
    watched: WatchedRow,
}

/// "Recently watched" with the cards of plugins in it. The catalog has only the titles of TMDB in that row. The disk
/// gives both together, unless the plugins open after Home shows up: it does not wait for them.
#[derive(Default)]
struct WatchedRow {
    /// Empty when the user has watched no card. Those read before stay until the next ones come.
    titles: Vec<TitleCard>,
    reading: Bind<Vec<TitleCard>, JobError>,
    read_for: ReadFor,
}

/// The catalog that [`WatchedRow`] was last read for. Each comes with a "recently watched" row that was just read, so
/// this one is read then too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
enum ReadFor {
    #[default]
    None,
    Disk,
    Live,
}

impl HomeScreen {
    pub(crate) fn refresh(&mut self) {
        self.cache.invalidate();
        self.mixed.watched.refresh();
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) -> Option<NavAction> {
        if let Some(problem) = gate::tmdb_key_problem(&svc.settings) {
            return gate::tmdb_key(ui, theme, problem);
        }

        self.cache.sync_lang(svc.settings.general.language);

        let language = svc.settings.general.language.tmdb_code();
        let registry = svc.plugins.registry().cloned();
        let read = jobs::cached_home(svc.db.clone(), registry, language, svc.watch_saves.clone());
        let hydrated = self.cache.hydrate(read);

        if !hydrated {
            widgets::page_spinner(ui, theme);
            return None;
        }

        if let Some(titles) = self.cache.disk.as_mut().and_then(|disk| disk.watched.take()) {
            self.mixed.watched.show(titles);
        }

        let read_for = if self.cache.bind.is_ok() { ReadFor::Live } else { ReadFor::Disk };
        self.mixed.watched.keep_up(svc, read_for);

        let disk_fresh = self.cache.disk.as_ref().is_some_and(|disk| disk.is_fresh);
        let tmdb = svc.tmdb_ctx();
        let db = svc.db.clone();
        let saves = &svc.watch_saves;
        let outcome = self.cache.resolve(disk_fresh, || jobs::load_home(tmdb, db, saves.clone()));

        let mut retry = false;
        let action = match outcome.view {
            super::swr::Swr::Live => match self.cache.bind.read() {
                Some(Ok(catalog)) => catalog_view(ui, catalog, &mut self.mixed, svc, theme),
                _ => None,
            },
            super::swr::Swr::Disk => match self.cache.disk.as_ref() {
                Some(disk) => catalog_view(ui, &disk.catalog, &mut self.mixed, svc, theme),
                None => None,
            },
            super::swr::Swr::Failed => {
                let error = UserError::from_read(self.cache.bind.read().as_ref());
                let choice = error_page(ui, theme, &error);
                retry = choice == Some(ErrorChoice::Retry);
                choice.and_then(ErrorChoice::nav)
            }
            super::swr::Swr::Pending => {
                widgets::page_spinner(ui, theme);
                None
            }
        };

        if retry {
            self.refresh();
        }

        action
    }
}

impl super::LiveTmdb for HomeScreen {
    fn forget_live(&mut self) {
        self.refresh();
    }
}

impl MixedRows {
    /// `None` for a row that shows what the catalog has of it.
    fn titles(&mut self, id: HomeRowId, library: &Library) -> Option<&[TitleCard]> {
        match id {
            HomeRowId::Watching => Some(self.watching.get(library, |library| listed(library, ListStatus::Watching))),
            HomeRowId::Planned => Some(self.planned.get(library, |library| listed(library, ListStatus::Planned))),
            HomeRowId::RecentlyWatched => Some(self.watched.titles.as_slice()).filter(|titles| !titles.is_empty()),
            HomeRowId::NowPlaying
            | HomeRowId::TrendingDay
            | HomeRowId::TrendingWeek
            | HomeRowId::PopularMovies
            | HomeRowId::PopularTv
            | HomeRowId::TopRatedMovies
            | HomeRowId::TopRatedTv => None,
        }
    }
}

impl WatchedRow {
    /// What is on its way is older than what is read next.
    fn refresh(&mut self) {
        self.reading.clear();
        self.read_for = ReadFor::None;
    }

    /// The disk gave them with the catalog.
    fn show(&mut self, titles: Vec<TitleCard>) {
        self.titles = titles;
        self.read_for = ReadFor::Disk;
    }

    /// Once a frame, with the catalog that is on screen or about to be.
    fn keep_up(&mut self, svc: &Services, catalog: ReadFor) {
        let Some(registry) = svc.plugins.registry() else { return };

        match self.reading.take() {
            Some(Ok(titles)) => self.titles = titles,
            Some(Err(error)) => {
                let error: &dyn Error = &error;
                warn!(error, "failed to read which plugin cards were watched");
            }
            None => {}
        }

        if self.read_for >= catalog {
            return;
        }

        self.read_for = catalog;
        self.reading.request(jobs::watched_with_cards(svc.db.clone(), Arc::clone(registry), svc.watch_saves.clone()));
    }
}

/// List shelves read the live library so a status change shows without reloading Home.
fn listed(library: &Library, status: ListStatus) -> Vec<TitleCard> {
    let titles = library.list(LibraryList::Status(status), None);

    titles.into_iter().take(RECENT_ROW_LIMIT).map(TitleCard::from).collect()
}

fn catalog_view(
    ui: &mut Ui,
    catalog: &HomeCatalog,
    mixed: &mut MixedRows,
    svc: &Services,
    theme: &Theme,
) -> Option<NavAction> {
    let hidden = &svc.settings.general.hidden_home_rows;
    let mut action = None;
    scroll::vertical(ui, "home-page", |ui| {
        for row in &catalog.rows {
            if hidden.contains(&row.id) {
                continue;
            }

            let nav = match mixed.titles(row.id, &svc.library) {
                Some(titles) => titles_shelf(ui, row.id, titles, svc, theme),
                None => catalog_shelf(ui, row, svc, theme),
            };

            if nav.is_some() {
                action = nav;
            }
        }
    });
    action
}

fn titles_shelf(ui: &mut Ui, id: HomeRowId, titles: &[TitleCard], svc: &Services, theme: &Theme) -> Option<NavAction> {
    if titles.is_empty() {
        return None;
    }

    shelf(ui, &Shelf { id: ShelfId::Home(id), items: titles, error: None }, svc, theme)
}

fn catalog_shelf(ui: &mut Ui, row: &HomeRow, svc: &Services, theme: &Theme) -> Option<NavAction> {
    if !row.id.is_remote() && row.items.is_empty() {
        return None;
    }

    let id = ShelfId::Home(row.id);

    shelf(ui, &Shelf { id, items: &row.items, error: row.error.as_deref() }, svc, theme)
}
