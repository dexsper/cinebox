//! Torrent explorer coordinator.

mod files;
mod list;
mod state;

pub(crate) use state::{
    FilesPane, MovieBits, ReadyFiles, TorrentFileRow, TorrentHits, TorrentState, season_episode_line,
};

use std::time::Duration;

use cinebox_core::{MediaDetails, MediaKind, QualityBand, Store, StoreError, TmdbId, tmdb_image_url};
use cinebox_torrserver::{AddSpec, TorrCard, encode_data};
use egui::{Align, Layout, Rect, RichText, Ui, UiBuilder, Vec2, pos2};
use egui_async::Bind;
use futures_util::future::OptionFuture;
use rust_i18n::t;
use tokio::task::JoinHandle;
use tracing::warn;

use self::files::FilesOutcome;
use self::list::ListOutcome;
use crate::app::nav::{MediaRef, NavAction, SettingsPage};
use crate::i18n::errors::UserError;
use crate::platform::{self, Compact};
use crate::screens::play::PlaySource;
use crate::screens::player::Played;
use crate::services::Services;
use crate::services::jobs::{self, JobError};
use crate::theme::Theme;
use crate::widgets::drawer::Overlay;
use crate::widgets::page_state::ErrorChoice;
use crate::widgets::{self, intro, poster, scroll};

/// Releases loaded longer ago are searched again when the page is opened.
const STALE_AFTER: Duration = Duration::from_mins(15);

/// Between the title's pane and the list.
const PANE_GAP: f32 = 12.0;
/// The title's poster above the list on an upright phone.
const NARROW_POSTER: Vec2 = Vec2::new(96.0, 144.0);
/// The title's column beside the list on a phone on its side: wider than its
/// poster, so the names under it do not break inside a word.
const SHORT_COLUMN_W: f32 = 184.0;

pub(crate) struct TorrentsScreen {
    state: Option<TorrentState>,
    details: Option<MediaDetails>,
    hits: Bind<Vec<cinebox_indexer::TorrentHit>, JobError>,
    opened: Bind<ReadyFiles, JobError>,
    local_hashes: Bind<(MediaKind, TmdbId, Vec<String>), String>,
    intro_at: Option<f64>,
    on_screen: bool,
    pending_play: Option<crate::screens::play::PlayRequest>,
    filters: Overlay,
}

impl Default for TorrentsScreen {
    fn default() -> Self {
        Self {
            state: None,
            details: None,
            hits: Bind::new(true),
            opened: Bind::new(true),
            local_hashes: Bind::new(true),
            intro_at: None,
            on_screen: false,
            pending_play: None,
            filters: Overlay::default(),
        }
    }
}

impl TorrentsScreen {
    pub(crate) fn ensure_open(&mut self, details: &MediaDetails, default_quality: &[QualityBand]) {
        if let Some(state) = &mut self.state {
            let same = state.matches(details.kind, details.id);
            if same {
                state.movie = MovieBits::from_details(details);
                self.details = Some(details.clone());
                return;
            }
        }

        self.state = Some(TorrentState::from_details(details, default_quality));
        self.details = Some(details.clone());
        self.hits = Bind::new(true);
        self.opened = Bind::new(true);
        self.intro_at = None;
        self.pending_play = None;
        self.filters.snap_shut();
    }

    pub(crate) fn take_play(&mut self) -> Option<crate::screens::play::PlayRequest> {
        self.pending_play.take()
    }

    pub(crate) fn leave_files_if_open(&mut self) -> bool {
        let Some(state) = &mut self.state else {
            return false;
        };
        if !state.files.is_open() {
            return false;
        }

        state.files.close();
        true
    }

    pub(crate) fn on_back(&mut self, now: f64) -> bool {
        if self.leave_files_if_open() {
            return true;
        }

        self.filters.on_back(now)
    }

    /// Back from the player: the files take its progress, and the release just
    /// played may have a new watch mark.
    pub(crate) fn after_playback(&mut self, svc: &Services, played: Option<Played>) {
        // Not read back from the database: the player saves in the background.
        let source = played.as_ref().map(|played| &played.source);
        if let Some(PlaySource::Torrent { hash, files, file_index, .. }) = source {
            self.take_progress(hash, files, *file_index);
        }

        self.retag_local_hits(svc, played.and_then(|played| played.saved));
    }

    fn take_progress(&mut self, hash: &str, played: &[TorrentFileRow], stopped: usize) {
        let Some(state) = &mut self.state else {
            return;
        };

        let FilesPane::Ready(ready) = &mut state.files else {
            return;
        };

        if ready.hash == hash {
            ready.take_progress(played, stopped);
        }
    }

    pub(crate) fn hide(&mut self) {
        self.on_screen = false;
        self.filters.snap_shut();
    }

    pub(crate) fn intro_animating(&self, now: f64) -> bool {
        intro::running(self.intro_at, now)
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme, media: MediaRef) -> Option<NavAction> {
        let now = ui.input(|i| i.time);
        let arriving = !self.on_screen;
        self.on_screen = true;

        let matches = self.state.as_ref().is_some_and(|state| state.matches(media.kind, media.id));
        if !matches {
            widgets::page_spinner(ui, theme);
            return None;
        }

        if arriving {
            self.intro_at = Some(now);
            self.retag_local_hits(svc, None);
            self.refresh_stale_hits();
        }
        self.apply_local_hits();

        self.poll_hits(svc, ui.ctx());
        self.poll_opened(svc, ui.ctx());

        let t = intro::t(self.intro_at, ui.input(|i| i.time));
        let mut listed = ListOutcome::default();
        let mut files = FilesOutcome::default();

        let full = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(full);

        let compact = platform::compact(ui.ctx());
        let page = Page { full, compact, t };
        let panes = panes(theme, page);

        ui.scope_builder(UiBuilder::new().max_rect(panes.movie).layout(Layout::top_down(Align::Min)), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(panes.movie));
            self.movie_pane(ui, svc, theme, page);
        });
        ui.scope_builder(UiBuilder::new().max_rect(panes.list).layout(Layout::top_down(Align::Min)), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(panes.list));
            let Some(state) = &mut self.state else { return };

            // A phone has no room for the modal: the files take the list's place until Back.
            if compact.is_some() && state.files.is_open() {
                files = files::files_panel(ui, state, svc, theme);
                return;
            }

            listed = list::list_pane(ui, state, theme, t, &mut self.filters);
        });

        let mut overlay = std::mem::take(&mut self.filters);
        if let Some(state) = &mut self.state {
            overlay.paint(ui, theme, "cinebox-torrent-filters", |ui, theme| {
                list::filters_drawer(ui, state, theme);
            });
        }
        self.filters = overlay;

        let open_files = self.state.as_mut().filter(|state| compact.is_none() && state.files.is_open());
        if let Some(state) = open_files {
            files = files::files_modal(ui.ctx(), state, svc, theme);
        }

        if listed.is_refresh_requested || listed.error_choice == Some(ErrorChoice::Retry) {
            self.refresh_hits();
        }

        if let Some(index) = listed.pick {
            self.pick_torrent(svc, index);
        }

        if files.error_choice == Some(ErrorChoice::Retry) {
            self.retry_files(svc);
        }

        if let Some(file_id) = files.pick_file {
            self.pick_file(file_id);
        }

        let files_fix = files.error_choice.and_then(ErrorChoice::nav);
        if files.is_closed || files_fix.is_some() {
            self.leave_files_if_open();
        }

        listed.error_choice.and_then(ErrorChoice::nav).or(files_fix)
    }

    fn movie_pane(&self, ui: &mut Ui, svc: &Services, theme: &Theme, page: Page) {
        let Some(state) = &self.state else {
            return;
        };

        let poster = poster_size(theme, page);
        match page.compact {
            None => left_pane(ui, svc, theme, state, poster),
            Some(Compact::Short) => short_column(ui, svc, theme, state, poster),
            Some(Compact::Narrow) => narrow_head(ui, svc, theme, state, poster),
        }
    }
}

/// The title's pane beside the list on the TV and the desktop.
fn left_pane(ui: &mut Ui, svc: &Services, theme: &Theme, state: &TorrentState, size: Vec2) {
    let Vec2 { x: poster_w, y: poster_h } = size;

    let head = state.movie.head_line.as_str();
    let overview_size = theme.text_small * 1.5;

    scroll::vertical(ui, "torrent-movie", |ui| {
        // The order of the hero on the media page, in a narrow column.
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let poster = poster::rounded_image(ui, Vec2::new(poster_w, poster_h), theme, || {
                svc.images.poster_path(state.movie.poster_path.as_deref(), svc.settings.tmdb.poster_size)
            });
            let marks = svc.tile_marks(state.kind, state.id);
            poster::paint_marks(ui, poster, marks, theme, poster::UNSCALED);

            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width());
                if !head.is_empty() {
                    ui.label(RichText::new(head).size(theme.text_section).color(theme.title));
                    ui.add_space(4.0);
                }

                ui.label(
                    RichText::new(&state.movie.title).font(theme.title_font(theme.text_display)).color(theme.title),
                );
                ui.add_space(8.0);

                widgets::rating::row(
                    ui,
                    theme,
                    state.movie.vote,
                    None, // MovieBits doesn't carry TMDB status
                    state.movie.certification.as_deref(),
                );

                if state.movie.genres_line.is_empty() {
                    return;
                }

                ui.add_space(6.0);
                ui.label(RichText::new(&state.movie.genres_line).size(theme.text_small).color(theme.muted));
            });
        });

        let Some(overview) = state.movie.overview.as_deref() else {
            return;
        };

        ui.add_space(18.0);
        ui.label(RichText::new(overview).size(overview_size).color(theme.body));
    });
}

/// On a phone on its side: a column as wide as the poster, the names under it.
fn short_column(ui: &mut Ui, svc: &Services, theme: &Theme, state: &TorrentState, poster: Vec2) {
    let sizes = head_sizes(theme, Some(Compact::Short));
    scroll::vertical(ui, "torrent-movie", |ui| {
        movie_poster(ui, svc, theme, state, poster);
        ui.add_space(8.0);
        movie_names(ui, theme, state, sizes);

        if state.movie.genres_line.is_empty() {
            return;
        }

        ui.add_space(4.0);
        ui.label(RichText::new(&state.movie.genres_line).size(theme.text_small).color(theme.muted));
    });
}

/// On an upright phone: a small poster with the names beside it, above the list.
fn narrow_head(ui: &mut Ui, svc: &Services, theme: &Theme, state: &TorrentState, poster: Vec2) {
    let sizes = head_sizes(theme, Some(Compact::Narrow));
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = PANE_GAP;
        movie_poster(ui, svc, theme, state, poster);

        let column_w = ui.available_width();
        ui.vertical(|ui| {
            ui.set_width(column_w);
            movie_names(ui, theme, state, sizes);
        });
    });
}

fn movie_poster(ui: &mut Ui, svc: &Services, theme: &Theme, state: &TorrentState, size: Vec2) {
    let poster = poster::rounded_image(ui, size, theme, || {
        svc.images.poster_path(state.movie.poster_path.as_deref(), svc.settings.tmdb.poster_size)
    });
    let marks = svc.tile_marks(state.kind, state.id);
    poster::paint_marks(ui, poster, marks, theme, poster::UNSCALED);
}

/// The head line over the title, at the sizes the media page's hero grows from.
fn movie_names(ui: &mut Ui, theme: &Theme, state: &TorrentState, sizes: HeadSizes) {
    let head = state.movie.head_line.as_str();
    if !head.is_empty() {
        ui.label(RichText::new(head).size(sizes.head).color(theme.title));
        ui.add_space(4.0);
    }

    ui.label(RichText::new(&state.movie.title).font(theme.title_font(sizes.title)).color(theme.title));
}

/// The page's area, the screen it lays out for and how far its intro has run.
#[derive(Clone, Copy)]
struct Page {
    full: Rect,
    compact: Option<Compact>,
    t: f32,
}

/// Where the title's pane and the release list go.
struct Panes {
    movie: Rect,
    list: Rect,
}

/// The title's pane beside the list, or on an upright phone above it. On a
/// phone both keep the media page's gap under the title bar.
fn panes(theme: &Theme, page: Page) -> Panes {
    let Page { full, compact, .. } = page;
    let (left_w, top) = match compact {
        None => (theme.explorer_left, full.top()),
        Some(Compact::Short) => (SHORT_COLUMN_W, full.top() + PANE_GAP),
        Some(Compact::Narrow) => {
            let head = Vec2::new(full.width(), poster_size(theme, page).y);
            let movie = Rect::from_min_size(pos2(full.left(), full.top() + PANE_GAP), head);
            let list = Rect::from_min_max(pos2(full.left(), movie.bottom() + PANE_GAP), full.right_bottom());

            return Panes { movie, list };
        }
    };

    let movie = Rect::from_min_size(pos2(full.left(), top), Vec2::new(left_w, full.bottom() - top));
    let list = Rect::from_min_max(pos2(movie.right() + PANE_GAP, top), full.right_bottom());

    Panes { movie, list }
}

/// The poster shrinks from the media page's hero as the page opens.
fn poster_size(theme: &Theme, page: Page) -> Vec2 {
    let t = page.t;
    let from = crate::screens::media::hero_poster(theme, page.compact, page.full.height());
    let to = head_sizes(theme, page.compact).poster;

    Vec2::new(intro::lerp(from.x, to.x, t), intro::lerp(from.y, to.y, t))
}

/// Poster and text sizes of the title on this page.
#[derive(Clone, Copy)]
pub(crate) struct HeadSizes {
    pub poster: Vec2,
    pub title: f32,
    pub head: f32,
}

/// Also where the media page's hero grows back from on Back.
#[must_use]
pub(crate) fn head_sizes(theme: &Theme, compact: Option<Compact>) -> HeadSizes {
    match compact {
        Some(Compact::Narrow) => HeadSizes { poster: NARROW_POSTER, title: theme.text_display, head: theme.text_small },
        None | Some(Compact::Short) => HeadSizes {
            poster: Vec2::new(theme.explorer_poster_w, theme.explorer_poster_h),
            title: theme.text_display,
            head: theme.text_section,
        },
    }
}

impl TorrentsScreen {
    /// Kick off the async watch-hash lookup; `apply_local_hits` picks up the
    /// result on a later frame.
    fn retag_local_hits(&mut self, svc: &Services, saved: Option<JoinHandle<()>>) {
        let Some(state) = &self.state else {
            return;
        };

        let Some(db) = svc.db.clone() else {
            return;
        };

        let kind = state.kind;
        let id = state.id;
        self.local_hashes.refresh(async move {
            let hashes = watched_releases(&db, kind, id, saved).await.map_err(|error| error.to_string())?;

            Ok((kind, id, hashes))
        });
    }

    fn apply_local_hits(&mut self) {
        let Some(Ok((kind, id, hashes))) = self.local_hashes.take() else {
            return;
        };

        let Some(state) = &mut self.state else {
            return;
        };

        if !state.matches(kind, id) {
            return;
        }

        state.mark_local_hashes(&hashes);
    }

    fn refresh_hits(&mut self) {
        self.hits.clear();
        let Some(state) = &mut self.state else {
            return;
        };

        state.set_hits(TorrentHits::Loading);
    }

    fn refresh_stale_hits(&mut self) {
        // The page reopened for the same title keeps its releases, so without this a release added to the
        // tracker later would only show up after a restart.
        let is_stale = self.hits.is_finished() && self.hits.since_completed() > STALE_AFTER.as_secs_f64();
        if is_stale {
            self.refresh_hits();
        }
    }

    fn poll_hits(&mut self, svc: &mut Services, ctx: &egui::Context) {
        if svc.settings.parser.url.trim().is_empty() {
            if let Some(state) = &mut self.state {
                state.set_hits(TorrentHits::Failed(needs_parser()));
            }
            return;
        }

        let bind_settled = self.hits.read().is_some();
        let waiting = self.state.as_ref().is_some_and(|state| matches!(state.hits, TorrentHits::Loading));

        if bind_settled && !waiting {
            return;
        }

        let Some(details) = self.details.clone() else {
            return;
        };

        let parser = jobs::ParserCtx::from(&svc.settings);
        let torr = jobs::TorrCtx::from(&svc.settings);
        let db = svc.db.clone();
        let Some(result) = self.hits.read_or_request(move || jobs::load_torrents(parser, torr, details, db)) else {
            ctx.request_repaint();
            return;
        };

        match result {
            Ok(hits) => {
                if let Some(state) = &mut self.state {
                    state.set_hits(TorrentHits::Ready(hits.clone()));
                }
            }
            Err(error) => {
                let error = UserError::from(error);
                svc.toasts.error(error.summary(), ctx.input(|i| i.time));

                if let Some(state) = &mut self.state {
                    state.set_hits(TorrentHits::Failed(error));
                }
            }
        }
    }

    fn poll_opened(&mut self, svc: &mut Services, ctx: &egui::Context) {
        let loading = self.state.as_ref().is_some_and(|state| matches!(state.files, FilesPane::Loading));
        if !loading {
            return;
        }

        let Some(result) = self.opened.read() else {
            return;
        };

        match result {
            Ok(ready) => {
                if let Some(state) = &mut self.state {
                    state.files = FilesPane::Ready(ready.clone());
                }
            }
            Err(error) => {
                let error = UserError::from(error);
                svc.toasts.error(error.summary(), ctx.input(|i| i.time));
                if let Some(state) = &mut self.state {
                    state.files = FilesPane::Failed(error);
                }
            }
        }
    }

    fn pick_torrent(&mut self, svc: &Services, index: usize) {
        let Some(state) = &mut self.state else {
            return;
        };
        let TorrentHits::Ready(hits) = &state.hits else {
            return;
        };
        let Some(hit) = hits.get(index) else {
            return;
        };
        if hit.magnet.is_empty() {
            return;
        }
        if svc.settings.torrserver.url.trim().is_empty() {
            state.files = FilesPane::Failed(needs_torrserver());
            return;
        }

        let category = match state.kind {
            MediaKind::Tv => "tv",
            MediaKind::Movie | MediaKind::Person => "movie",
        };
        let poster = tmdb_image_url(state.movie.poster_path.as_deref(), svc.settings.tmdb.poster_size.tmdb_path())
            .unwrap_or_default();
        let card = self.details.as_ref().map(|details| TorrCard::from_details(details, &poster));
        let spec = AddSpec {
            link: hit.magnet.clone(),
            title: state.movie.title.clone(),
            poster,
            category: category.to_owned(),
            data: card.as_ref().map(encode_data).unwrap_or_default(),
            save_to_db: svc.settings.torrserver.save_to_db,
        };
        self.request_open(svc, spec);
    }

    fn retry_files(&mut self, svc: &Services) {
        let Some(state) = &mut self.state else { return };

        let Some(spec) = state.pending_add.clone() else { return };

        if svc.settings.torrserver.url.trim().is_empty() {
            state.files = FilesPane::Failed(needs_torrserver());
            return;
        }

        self.request_open(svc, spec);
    }

    fn request_open(&mut self, svc: &Services, spec: AddSpec) {
        let Some(state) = &mut self.state else {
            return;
        };

        state.pending_add = Some(spec.clone());
        state.pick_gen += 1;
        state.files = FilesPane::Loading;
        let torr = jobs::TorrCtx::from(&svc.settings);
        let tmdb = svc.tmdb_ctx();
        let movie = state.movie.clone();
        let target = jobs::OpenTarget { kind: state.kind, id: state.id, runtime_minutes: state.runtime_minutes };
        let request = jobs::OpenMagnet { spec, movie, target };
        self.opened.clear();
        self.opened.request(jobs::open_magnet(torr, tmdb, request, svc.db.clone()));
    }

    /// Hand off to the player immediately; buffering (if any) is the player's job.
    fn pick_file(&mut self, file_id: i32) {
        let Some(state) = &mut self.state else {
            return;
        };
        let Some(ready) = state.files.ready() else {
            return;
        };

        let Some(file_index) = ready.files.iter().position(|file| file.id == file_id) else {
            return;
        };

        let Some(file) = ready.files.get(file_index) else {
            return;
        };

        self.pending_play = Some(crate::screens::play::PlayRequest {
            card: crate::screens::play::WatchCard {
                kind: state.kind,
                id: state.id,
                section: state.movie.section,
                title: state.movie.title.clone(),
                poster_path: state.movie.poster_path.clone(),
                year: state.movie.year,
                vote: state.movie.vote,
            },
            title: file.title.clone(),
            backdrop_path: state.movie.backdrop_path.clone(),
            source: PlaySource::Torrent {
                hash: ready.hash.clone(),
                files: ready.files.clone(),
                file_index,
                start: file.timecode,
            },
        });
    }
}

/// Releases of the title watched before, read once `saved` has written the last one.
async fn watched_releases(
    db: &Store,
    kind: MediaKind,
    id: TmdbId,
    saved: Option<JoinHandle<()>>,
) -> Result<Vec<String>, StoreError> {
    if let Some(Err(error)) = OptionFuture::from(saved).await {
        warn!(%error, "saving watch progress failed");
    }

    db.watch_release_hashes(kind, id).await
}

fn needs_parser() -> UserError {
    UserError::new(t!("torrents.need_parser")).fix(SettingsPage::Parser)
}

fn needs_torrserver() -> UserError {
    UserError::new(t!("torrents.need_torrserver")).fix(SettingsPage::TorrServer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::db_block_on;

    #[test]
    fn intro_finishes_and_restarts_after_hide() {
        let mut screen = TorrentsScreen { intro_at: Some(0.0), on_screen: true, ..TorrentsScreen::default() };
        assert!(!screen.intro_animating(10.0));

        screen.hide();
        assert!(!screen.on_screen);

        screen.on_screen = true;
        screen.intro_at = Some(10.0);
        assert!(screen.intro_animating(10.05));
    }

    fn test_state(hits: TorrentHits) -> TorrentState {
        TorrentState {
            kind: MediaKind::Movie,
            id: TmdbId::new(1),
            movie: MovieBits {
                title: String::from("Dune"),
                overview: None,
                year: Some(2021),
                vote: None,
                certification: None,
                poster_path: None,
                backdrop_path: None,
                number_of_seasons: None,
                section: cinebox_core::Section::Movies,
                head_line: String::from("2021"),
                genres_line: String::new(),
            },
            year: Some(2021),
            runtime_minutes: None,
            hits,
            filter: cinebox_indexer::TorrentFilter::default(),
            sort: cinebox_indexer::SortMode::Popular,
            files: FilesPane::Closed,
            pick_gen: 0,
            pending_add: None,
            view_key: None,
            visible: Vec::new(),
            rows: widgets::lazy_rows::LazyRows::default(),
        }
    }

    #[test]
    fn refresh_hits_retries_failed() {
        let state = Some(test_state(TorrentHits::Failed(UserError::new("down"))));

        let mut screen = TorrentsScreen { state, ..TorrentsScreen::default() };

        screen.refresh_hits();

        assert!(matches!(screen.state.as_ref().map(|torrent| &torrent.hits), Some(TorrentHits::Loading)));
    }

    #[test]
    fn mark_local_hashes_promotes_ready_hits() {
        let hash = String::from("dddddddddddddddddddddddddddddddddddddddd");
        let hit = cinebox_indexer::TorrentHit::new(
            cinebox_indexer::Hit {
                title: String::from("Dune.2021.1080p"),
                tracker: String::from("rutracker"),
                size_bytes: 1,
                seeders: 1,
                peers: 0,
                magnet: format!("magnet:?xt=urn:btih:{hash}&dn=dune"),
                published: String::new(),
            },
            None,
            &[],
            &[],
        );
        let mut state = test_state(TorrentHits::Ready(vec![hit]));

        state.mark_local_hashes(&[hash]);

        let TorrentHits::Ready(hits) = &state.hits else {
            panic!("hits should stay ready");
        };
        assert_eq!(hits[0].local_rank, Some(0));
    }

    #[test]
    fn watched_releases_waits_for_the_progress_being_saved() -> Result<(), StoreError> {
        let db = std::sync::Arc::new(db_block_on(Store::memory())?);
        let hash = String::from("eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee");
        let entry = cinebox_core::WatchHistoryEntry {
            kind: MediaKind::Movie,
            id: TmdbId::new(1),
            section: cinebox_core::Section::Movies,
            title: String::from("Dune"),
            poster_path: None,
            year: Some(2021),
            vote: None,
            season: None,
            episode: None,
            episode_title: None,
            time: 60.0,
            duration: 9000.0,
        };

        let writer = db.clone();
        let history_hash = hash.clone();
        let saved = egui_async::bind::ASYNC_RUNTIME.spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let written = writer.upsert_watch_history(&entry, Some(&history_hash)).await;
            assert!(written.is_ok(), "{written:?}");
        });

        let watched = watched_releases(&db, MediaKind::Movie, TmdbId::new(1), Some(saved));

        assert_eq!(db_block_on(watched)?, vec![hash]);
        Ok(())
    }
}
