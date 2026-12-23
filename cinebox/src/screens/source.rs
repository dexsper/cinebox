//! The page of a plugin's source: its releases of a title and the files of the open one.

mod list;
mod state;

use std::sync::Arc;

use cinebox_core::MediaDetails;
use cinebox_plugins::{CallError, Language, Release, SourceId};
use egui::{Align, Context, Layout, Rect, Ui, UiBuilder};
use egui_async::Bind;
use tracing::warn;

use self::list::{ListOutcome, Releases, release_list};
use self::state::SourceState;
use crate::app::nav::{MediaRef, NavAction};
use crate::i18n::errors::UserError;
use crate::platform;
use crate::screens::files::{FilesOutcome, FilesPane, files_modal, files_panel};
use crate::screens::play::{PlayRequest, PlaySource};
use crate::screens::player::Played;
use crate::screens::source_popup::PickedSource;
use crate::screens::title_pane::{Look, Page, panes};
use crate::screens::torrents::{LIST_APPEARS_AT, STALE_AFTER};
use crate::services::Services;
use crate::services::jobs::{self, JobError, OpenRelease, ReleaseFiles};
use crate::services::plugins::Plugins;
use crate::theme::Theme;
use crate::widgets::page_state::ErrorChoice;
use crate::widgets::{self, intro};

pub(crate) struct SourceScreen {
    state: Option<SourceState>,
    loading: Bind<Vec<Release>, JobError>,
    opening: Bind<ReleaseFiles, JobError>,
    remembering: Bind<(), JobError>,
    intro_at: Option<f64>,
    is_on_screen: bool,
    pending_play: Option<PlayRequest>,

    /// The language the plugins answered in. `None` before the first frame.
    language: Option<Language>,
}

#[derive(Default)]
struct Shown {
    list: ListOutcome,
    files: FilesOutcome,
}

impl Default for SourceScreen {
    fn default() -> Self {
        Self {
            state: None,
            loading: plugin_call(),
            opening: plugin_call(),
            remembering: Bind::new(true),
            intro_at: None,
            is_on_screen: false,
            pending_play: None,
            language: None,
        }
    }
}

impl SourceScreen {
    pub(crate) fn open(&mut self, details: &MediaDetails, picked: PickedSource) {
        let media = MediaRef { kind: details.kind, id: details.id };
        let is_open = self.is_for(media) && self.source() == Some(&picked.entry.id);
        if let Some(state) = self.state.as_mut().filter(|_| is_open) {
            state.reopen(details, picked);
            return;
        }

        self.state = Some(SourceState::new(details, picked));
        self.loading.clear();
        self.opening.clear();
        self.intro_at = None;
        self.pending_play = None;
    }

    /// `None` before the page is opened.
    #[must_use]
    pub(crate) fn source(&self) -> Option<&SourceId> {
        self.state.as_ref().map(SourceState::source)
    }

    /// Whether the page is open for this title.
    #[must_use]
    pub(crate) fn is_for(&self, media: MediaRef) -> bool {
        self.state.as_ref().is_some_and(|state| state.is_for(media))
    }

    pub(crate) fn take_play(&mut self) -> Option<PlayRequest> {
        self.pending_play.take()
    }

    /// Closes the files. `false` when that leaves nothing to choose from, so that Back leaves the page too.
    pub(crate) fn on_back(&mut self) -> bool {
        let Some(state) = &self.state else { return false };

        if !state.files.is_open() {
            return false;
        }

        let has_choice = !state.has_single_release();
        self.close_files();

        has_choice
    }

    /// The open files take the progress of the player.
    pub(crate) fn after_playback(&mut self, played: Option<Played>) {
        let Some(Played { source: PlaySource::Plugin(play), .. }) = played else { return };

        let Some(state) = &mut self.state else { return };

        state.take_progress(&play);
    }

    pub(crate) fn hide(&mut self) {
        self.is_on_screen = false;
    }

    pub(crate) fn intro_animating(&self, now: f64) -> bool {
        intro::running(self.intro_at, now)
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) -> Option<NavAction> {
        if self.state.is_none() {
            widgets::page_spinner(ui, theme);
            return None;
        }

        let now = ui.input(|input| input.time);
        self.follow_language(&svc.plugins);
        self.arrive(svc, now);
        self.poll_remembering();
        self.poll_releases(svc, ui.ctx());
        self.open_single_release(svc);
        self.poll_files(svc, ui.ctx());

        let shown = self.page(ui, Look { svc, theme });
        let list_fix = self.act_on_list(svc, &shown.list);
        let files_fix = self.act_on_files(svc, &shown.files);

        list_fix.or(files_fix)
    }

    // The first language seen is only recorded; a later one loads the page again.
    fn follow_language(&mut self, plugins: &Plugins) {
        let Some(language) = plugins.language() else { return };

        let previous = self.language.replace(language);
        if previous.is_none_or(|previous| previous == language) {
            return;
        }

        if let Some(state) = &mut self.state {
            state.rename(plugins.sources());
        }

        self.close_files();
        self.refresh_releases();
    }

    fn arrive(&mut self, svc: &Services, now: f64) {
        if self.is_on_screen {
            return;
        }

        self.is_on_screen = true;
        self.intro_at = Some(now);
        self.refresh_stale_releases();
        self.remember_source(svc);
    }

    // The popup focuses this source the next time.
    fn remember_source(&mut self, svc: &Services) {
        let Some(state) = &self.state else { return };

        let Some(registry) = svc.plugins.registry() else { return };

        let job = jobs::remember_source(Arc::clone(registry), state.card_key(), state.source().clone());
        self.remembering.refresh(job);
    }

    fn poll_remembering(&mut self) {
        if let Some(Err(error)) = self.remembering.take() {
            warn!(%error, "failed to remember the source of a title");
        }
    }

    fn refresh_stale_releases(&mut self) {
        let is_old = self.loading.since_completed() > STALE_AFTER.as_secs_f64();
        if is_old && !self.loading.is_pending() {
            self.refresh_releases();
        }
    }

    fn refresh_releases(&mut self) {
        let Some(state) = &mut self.state else { return };

        state.releases = Releases::Loading;
        self.loading.clear();
    }

    fn poll_releases(&mut self, svc: &mut Services, ctx: &Context) {
        let Some(state) = &mut self.state else { return };

        if !matches!(state.releases, Releases::Loading) {
            return;
        }

        let Some(registry) = svc.plugins.registry() else {
            state.releases = Releases::Failed(no_plugin());
            return;
        };

        if self.loading.is_idle() {
            let PickedSource { entry, found } = state.picked.clone();
            self.loading.request(jobs::load_releases(Arc::clone(registry), entry.id, found));
        }

        let Some(result) = self.loading.take() else {
            ctx.request_repaint();
            return;
        };

        match result {
            Ok(releases) => state.show_releases(releases),
            Err(error) => state.releases = Releases::Failed(report(&error, svc, ctx)),
        }
    }

    fn open_single_release(&mut self, svc: &Services) {
        let Some(state) = &mut self.state else { return };

        let Some(release) = state.take_single_release() else { return };

        self.open_release(svc, release);
    }

    fn open_release(&mut self, svc: &Services, release: Release) {
        let Some(state) = &mut self.state else { return };

        state.opened = Some(release.clone());

        let Some(registry) = svc.plugins.registry() else {
            state.files = FilesPane::Failed(no_plugin());
            return;
        };

        let request = OpenRelease {
            registry: Arc::clone(registry),
            source: state.source().clone(),
            release,
            target: state.target(),
            db: svc.db.clone(),
        };

        state.files = FilesPane::Loading;
        self.opening.refresh(jobs::open_release(request));
    }

    fn poll_files(&mut self, svc: &mut Services, ctx: &Context) {
        let Some(state) = &mut self.state else { return };

        if !matches!(state.files, FilesPane::Loading) {
            return;
        }

        let Some(result) = self.opening.take() else { return };

        match result {
            Ok(opened) => state.show_files(opened),
            Err(error) => state.files = FilesPane::Failed(report(&error, svc, ctx)),
        }

        // Only here, where the files have just come, so that Back from the player does not start the file again.
        if let Some(file_id) = state.single_file() {
            self.play_file(file_id);
        }
    }

    fn play_file(&mut self, file_id: i32) {
        let Some(state) = &self.state else { return };

        self.pending_play = state.play_request(file_id);
    }

    fn close_files(&mut self) {
        let Some(state) = &mut self.state else { return };

        state.files.close();
        self.opening.clear();
    }

    fn page(&mut self, ui: &mut Ui, look: Look<'_>) -> Shown {
        let Some(state) = &mut self.state else { return Shown::default() };

        let full = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(full);

        let compact = platform::compact(ui.ctx());
        let progress = intro::t(self.intro_at, ui.input(|input| input.time));
        let page = Page { full, compact, t: progress };
        let panes = panes(look.theme, page);
        let mut shown = Shown::default();

        in_pane(ui, panes.movie, |ui| state.title_pane().show(ui, look, page));
        in_pane(ui, panes.list, |ui| {
            // A phone has no room for the modal: the files take the list's place until Back.
            if compact.is_some() && state.files.is_open() {
                shown.files = files_panel(ui, state.file_list(), look);
                return;
            }

            if progress < LIST_APPEARS_AT {
                return;
            }

            shown.list = release_list(ui, look.theme, state.release_view());
        });

        if compact.is_none() && state.files.is_open() {
            shown.files = files_modal(ui.ctx(), state.file_list(), look);
        }

        shown
    }

    fn act_on_list(&mut self, svc: &Services, list: &ListOutcome) -> Option<NavAction> {
        if list.error_choice == Some(ErrorChoice::Retry) {
            self.refresh_releases();
        }

        let state = self.state.as_ref()?;
        let picked = list.pick.and_then(|index| state.release(index)).cloned();
        if let Some(release) = picked {
            self.open_release(svc, release);
        }

        list.error_choice.and_then(ErrorChoice::nav)
    }

    fn act_on_files(&mut self, svc: &Services, files: &FilesOutcome) -> Option<NavAction> {
        if files.error_choice == Some(ErrorChoice::Retry) {
            self.retry_files(svc);
        }

        if let Some(file_id) = files.pick_file {
            self.play_file(file_id);
        }

        let fix = files.error_choice.and_then(ErrorChoice::nav);
        if files.is_closed || fix.is_some() {
            self.close_files();
        }

        fix
    }

    fn retry_files(&mut self, svc: &Services) {
        let Some(state) = &self.state else { return };

        let Some(release) = state.opened.clone() else { return };

        self.open_release(svc, release);
    }
}

// Given up as soon as nobody waits for it.
fn plugin_call<T: 'static>() -> Bind<T, JobError> {
    let mut call = Bind::new(true);
    call.set_abort(true);

    call
}

fn no_plugin() -> UserError {
    UserError::from(&CallError::Unavailable)
}

fn report(error: &JobError, svc: &mut Services, ctx: &Context) -> UserError {
    let error = UserError::from(error);
    svc.toasts.error(error.summary(), ctx.input(|input| input.time));

    error
}

fn in_pane(ui: &mut Ui, pane: Rect, add: impl FnOnce(&mut Ui)) {
    let builder = UiBuilder::new().max_rect(pane).layout(Layout::top_down(Align::Min));

    ui.scope_builder(builder, |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(pane));
        add(ui);
    });
}

#[cfg(test)]
mod tests {
    use cinebox_core::{MediaKind, TmdbId};
    use cinebox_plugins::{FoundTitle, PluginId};

    use super::*;
    use crate::screens::files::{ReadyFiles, TorrentFileRow, test_row};
    use crate::services::plugins::SourceEntry;

    const FILM: MediaRef = MediaRef { kind: MediaKind::Movie, id: TmdbId::new(603) };
    const OTHER_FILM: MediaRef = MediaRef { kind: MediaKind::Movie, id: TmdbId::new(604) };

    fn details(media: MediaRef) -> MediaDetails {
        MediaDetails {
            id: media.id,
            kind: media.kind,
            title: String::from("The Matrix"),
            original_title: None,
            romanized_title: None,
            imdb_id: None,
            original_language: None,
            tagline: None,
            overview: None,
            year: Some(1999),
            released: None,
            status: None,
            runtime_minutes: Some(136),
            number_of_seasons: None,
            number_of_episodes: None,
            certification: None,
            vote: None,
            budget: None,
            genre_ids: Vec::new(),
            genres: Vec::new(),
            countries: Vec::new(),
            poster_path: None,
            backdrop_path: None,
            directors: Vec::new(),
            cast: Vec::new(),
            collection: Vec::new(),
            recommendations: Vec::new(),
            similar: Vec::new(),
            trailers: Vec::new(),
        }
    }

    fn picked(source: &str) -> PickedSource {
        let plugin = PluginId::parse("com.example.films").unwrap();
        let id = SourceId { plugin, source: source.to_owned() };
        let entry = SourceEntry { id, title: source.to_owned(), plugin_name: String::from("Films") };
        let title = jobs::source_title(&details(FILM));

        PickedSource { entry, found: FoundTitle { title, data: serde_json::Value::Null } }
    }

    fn opened_files(rows: Vec<TorrentFileRow>) -> ReleaseFiles {
        ReleaseFiles { rows: ReadyFiles::from_rows(String::from("dub"), rows), handles: Arc::default() }
    }

    fn open_screen() -> SourceScreen {
        let mut screen = SourceScreen::default();
        screen.open(&details(FILM), picked("hd"));
        screen.state.as_mut().unwrap().releases = Releases::Ready(Vec::new());

        screen
    }

    fn screen_with_files(rows: Vec<TorrentFileRow>) -> SourceScreen {
        let mut screen = open_screen();
        screen.state.as_mut().unwrap().show_files(opened_files(rows));

        screen
    }

    fn played(request: PlayRequest) -> Played {
        Played { source: request.source, saved: None }
    }

    #[test]
    fn the_same_title_and_source_keep_the_releases() {
        let mut screen = open_screen();

        screen.open(&details(FILM), picked("hd"));

        assert!(matches!(screen.state.unwrap().releases, Releases::Ready(_)));
    }

    #[test]
    fn another_source_loads_its_own_releases() {
        let mut screen = open_screen();

        screen.open(&details(FILM), picked("sd"));

        assert!(matches!(screen.state.unwrap().releases, Releases::Loading));
    }

    #[test]
    fn another_title_loads_its_own_releases() {
        let mut screen = open_screen();

        screen.open(&details(OTHER_FILM), picked("hd"));

        assert!(screen.is_for(OTHER_FILM));
        assert!(matches!(screen.state.unwrap().releases, Releases::Loading));
    }

    #[test]
    fn a_failed_list_is_loaded_again_when_the_page_opens_again() {
        let mut screen = open_screen();
        screen.state.as_mut().unwrap().releases = Releases::Failed(no_plugin());

        screen.open(&details(FILM), picked("hd"));

        assert!(matches!(screen.state.unwrap().releases, Releases::Loading));
    }

    #[test]
    fn there_is_no_source_before_the_page_opens() {
        let screen = SourceScreen::default();

        assert_eq!(screen.source(), None);
        assert!(!screen.is_for(FILM));
    }

    #[test]
    fn back_closes_the_files_first() {
        let mut screen = screen_with_files(vec![test_row(0), test_row(1)]);

        let is_first_handled = screen.on_back();
        let is_second_handled = screen.on_back();

        assert!(is_first_handled);
        assert!(!is_second_handled);
    }

    #[test]
    fn a_release_without_files_is_a_failure() {
        let screen = screen_with_files(Vec::new());

        assert!(matches!(screen.state.unwrap().files, FilesPane::Failed(_)));
    }

    #[test]
    fn a_picked_file_plays_from_its_timecode() {
        let started = TorrentFileRow { timecode: 60.0, ..test_row(1) };
        let mut screen = screen_with_files(vec![test_row(0), started]);

        screen.play_file(1);

        let request = screen.take_play().unwrap();
        let play = request.source.plugin().unwrap();
        assert_eq!(play.file_index, 1);
        assert!((play.start - 60.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_picked_file_names_its_title_and_release() {
        let mut screen = screen_with_files(vec![test_row(0)]);

        screen.play_file(0);

        let request = screen.take_play().unwrap();
        let play = request.source.plugin().unwrap();
        assert_eq!(play.card, "movie:603");
        assert_eq!(play.release, "dub");
    }

    #[test]
    fn a_picked_file_has_no_link_yet() {
        let mut screen = screen_with_files(vec![test_row(0)]);

        screen.play_file(0);

        let request = screen.take_play().unwrap();
        let play = request.source.plugin().unwrap();
        assert_eq!(play.stream, None);
    }

    #[test]
    fn back_from_the_player_does_not_start_the_file_again() {
        let mut screen = screen_with_files(vec![test_row(0)]);
        screen.play_file(0);
        let request = screen.take_play().unwrap();

        screen.after_playback(Some(played(request)));

        assert!(screen.take_play().is_none());
    }

    #[test]
    fn the_open_files_take_the_progress_of_the_player() {
        let mut screen = screen_with_files(vec![test_row(0), test_row(1)]);
        screen.play_file(1);
        let mut request = screen.take_play().unwrap();
        request.source.set_current_timecode(90.0);

        screen.after_playback(Some(played(request)));

        let state = screen.state.unwrap();
        let ready = state.files.ready().unwrap();
        assert_eq!(ready.files[1].timecode, 90.0);
        assert_eq!(ready.selected_id, Some(1));
    }

    #[test]
    fn the_intro_ends_after_a_while() {
        let screen = SourceScreen { intro_at: Some(10.0), ..SourceScreen::default() };

        let is_running_at_first = screen.intro_animating(10.05);
        let is_running_later = screen.intro_animating(20.0);

        assert!(is_running_at_first);
        assert!(!is_running_later);
    }
}
