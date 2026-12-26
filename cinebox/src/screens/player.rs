//! In-window player: full-bleed video, floating auto-hiding chrome, popups,
//! true OS fullscreen, a floating window, and a TorrServer buffering phase.

mod banner;
mod buffering;
mod card;
mod floating;
mod input;
mod menu_row;
mod overlay;
mod playlist_popup;
mod plugin;
mod plugin_events;
mod preparing;
mod progress;
mod session;
mod settings_popup;
mod skip;
mod skip_overlay;
mod sleep;
mod sleep_overlay;
mod volume;
mod window;

use std::sync::Arc;
use std::time::{Duration, Instant};

use cinebox_core::{DecodingMode, MediaDetails, PlayerSettings, TorrentPlaybackPrefs, VideoScale};
use cinebox_player::{Area, Decoding, Failure, Media, Player, StreamKind, SubtitleFile, Track, VideoOutput, fit_video};
use cinebox_skip::SegmentType;
use egui::{Align, Align2, Color32, CursorIcon, Rect, RichText, Sense, Ui, UiBuilder, pos2};
use egui_async::Bind;
use rust_i18n::t;
use tokio::task::JoinHandle;
use tracing::{info, trace, warn};

use self::buffering::{Buffering, PreloadMeter};
use self::overlay::{Activity, FooterOut, FooterView, SeekMark};
use self::plugin::PluginWatch;
use self::plugin_events::PluginEvents;
use self::preparing::Preparing;
use self::sleep::SleepTimer;
use self::window::{PlayerWindow, Stage};
use crate::app::nav::{MediaRef, NavAction};
use crate::i18n::errors::UserError;
use crate::platform::{MediaCommand, Orientation};
use crate::screens::play::{PlayOrigin, PlayRequest, PlaySource, WatchCard};
use crate::screens::title_pane::Look;
use crate::screens::torrents::TorrentFileRow;
use crate::services::jobs::{self, JobError};
use crate::services::{Services, db_block_on};
use crate::theme::{self, Theme};
use crate::widgets::flyout;
use crate::widgets::page_state::ErrorChoice;

#[expect(
    clippy::struct_excessive_bools,
    reason = "the player's own flags, mirrored each frame, beside the tail tracking"
)]
struct PlayerState {
    card: WatchCard,
    title: String,
    source: PlaySource,
    backdrop_path: Option<String>,
    is_paused: bool,
    time: f64,
    duration: f64,
    error: Option<String>,
    is_muted: bool,
    volume: f64,
    video_size: Option<[u32; 2]>,
    /// Drawn by the app when the player leaves subtitles to it.
    subtitle: Option<String>,
    loaded_at: Instant,
    decoder: Option<cinebox_player::VideoDecoder>,
    /// The start point was compared with the duration (see [`Self::track_tail`]).
    is_start_checked: bool,
    /// Playback was seen before the file's tail since it loaded; only then
    /// does its end move on to the next file.
    has_played_before_tail: bool,
    /// Seen running since it loaded, which only a plugin's stream notes.
    has_run: bool,
}

impl PlayerState {
    fn from_spec(spec: &LoadSpec) -> Self {
        Self {
            card: spec.card.clone(),
            title: spec.title.clone(),
            source: spec.source.clone(),
            backdrop_path: spec.backdrop_path.clone(),
            is_paused: false,
            time: spec.source.start_seconds(),
            duration: 0.0,
            error: None,
            is_muted: false,
            volume: 100.0,
            video_size: None,
            subtitle: None,
            loaded_at: Instant::now(),
            decoder: None,
            is_start_checked: false,
            has_played_before_tail: false,
            has_run: false,
        }
    }

    /// `None` for a card of a plugin: segments and saved choices go by the ids of TMDB.
    fn skip_target(&self) -> Option<skip::SkipTarget> {
        let MediaRef { kind, id } = self.card.id().tmdb()?;
        let current = self.files().get(self.file_index());
        let season = current.and_then(|file| file.season);
        let episode = current.and_then(|file| file.episode);

        Some(skip::SkipTarget { kind, tmdb_id: id, season, episode })
    }

    /// Feeds a position once the duration is known. `true` when the file was
    /// opened at its very end, watched before: it starts over rather than
    /// ending at once and handing over to the next file.
    fn track_tail(&mut self, time: f64, duration: f64) -> bool {
        let tail = finished_tail(duration);
        if time < tail {
            self.has_played_before_tail = true;
        }

        if self.is_start_checked {
            return false;
        }

        self.is_start_checked = true;
        self.source.start_seconds() >= tail
    }

    #[must_use]
    fn has_next(&self) -> bool {
        self.source.has_next()
    }

    #[must_use]
    fn files(&self) -> &[TorrentFileRow] {
        self.source.files()
    }

    #[must_use]
    fn file_index(&self) -> usize {
        self.source.file_index()
    }

    #[must_use]
    fn torrent_hash(&self) -> Option<&str> {
        self.source.torrent_hash()
    }

    #[must_use]
    fn is_youtube(&self) -> bool {
        self.source.is_youtube()
    }

    #[must_use]
    fn is_plugin(&self) -> bool {
        self.source.plugin().is_some()
    }

    #[must_use]
    fn is_live(&self) -> bool {
        self.source.is_live()
    }

    #[must_use]
    fn playhead(&self) -> skip::Playhead {
        skip::Playhead { time_secs: self.time, duration_secs: self.duration, is_paused: self.is_paused }
    }
}

/// What [`PlayerScreen::stop`] leaves behind.
pub(crate) struct Played {
    pub source: PlaySource,
    /// The database write of the progress, still running in the background.
    pub saved: Option<JoinHandle<()>>,
}

enum PlayerPhase {
    Buffering(Buffering),
    Preparing(Preparing),
    Playing(PlayerState),
}

impl PlayerPhase {
    fn into_source(self) -> PlaySource {
        match self {
            Self::Playing(state) => state.source,
            Self::Buffering(state) => PlaySource::Torrent {
                hash: state.hash,
                files: state.files,
                file_index: state.file_index,
                start: state.resume_at,
            },
            Self::Preparing(state) => PlaySource::Plugin(state.play),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Popup {
    None,
    Settings(settings_popup::Page),
    Playlist,
    Volume,
    Sleep,
}

/// Everything one load needs; the single path shared by start / next / prev / jump.
struct LoadSpec {
    card: WatchCard,
    title: String,
    source: PlaySource,
    backdrop_path: Option<String>,
}

/// The video `PaintCallback` closure, reused across frames while the player
/// stays the same.
struct VideoCallback {
    player: Arc<dyn Player>,
    callback: Arc<egui_glow::CallbackFn>,
}

pub(crate) struct PlayerScreen {
    phase: Option<PlayerPhase>,
    window: PlayerWindow,
    activity: Activity,
    /// TV: the D-pad was on the transport controls, so Back hides them first.
    has_controls_focus: bool,
    /// Play/pause takes the focus once the footer is drawn.
    is_play_focus_pending: bool,
    popup: Popup,
    /// See [`settings_popup::View::left`].
    settings_left: Option<settings_popup::Page>,
    playlist: playlist_popup::PlaylistState,
    prefs: TorrentPlaybackPrefs,
    /// Ends with what was chosen for a plugin's release. `Some` only while they are still looked up, and until then
    /// nothing of it plays.
    release_prefs: Option<Bind<TorrentPlaybackPrefs, JobError>>,
    sub_scale: f64,
    sub_delay: f64,
    /// The volume changed since the settings were last saved.
    is_volume_dirty: bool,
    last_progress: Option<progress::SavedProgress>,
    viewed_job: Bind<(), JobError>,
    skip_state: skip::SkipState,
    skip_save_job: Bind<(), JobError>,
    video_cb: Option<VideoCallback>,
    session: session::MediaSession,
    /// Taps on the video on a touch screen.
    taps: input::Taps,
    clicks: input::Clicks,
    /// The last run of relative seeks, shown in the seek bar's grown playhead.
    seek_mark: Option<SeekMark>,
    /// Kept across the files of one playback, cleared when it stops.
    sleep: SleepTimer,
    plugin_watch: PluginWatch,
    /// Kept across the files of one playback: a file starts only after the one before it has stopped.
    plugin_events: Option<PluginEvents>,
    /// Ends with what is known of the title. `Some` only while a playback that a card started waits for it.
    details: Option<Bind<Option<Box<MediaDetails>>, JobError>>,
}

impl Default for PlayerScreen {
    fn default() -> Self {
        Self {
            phase: None,
            window: PlayerWindow::default(),
            activity: Activity::new(),
            has_controls_focus: false,
            is_play_focus_pending: false,
            popup: Popup::None,
            settings_left: None,
            playlist: playlist_popup::PlaylistState::default(),
            prefs: TorrentPlaybackPrefs::default(),
            release_prefs: None,
            sub_scale: 1.0,
            sub_delay: 0.0,
            is_volume_dirty: false,
            last_progress: None,
            viewed_job: Bind::new(true),
            skip_state: skip::SkipState::default(),
            skip_save_job: Bind::new(true),
            video_cb: None,
            session: session::MediaSession::default(),
            taps: input::Taps::default(),
            clicks: input::Clicks::default(),
            seek_mark: None,
            sleep: SleepTimer::default(),
            plugin_watch: PluginWatch::default(),
            plugin_events: None,
            details: None,
        }
    }
}

impl PlayerScreen {
    pub(crate) fn start(&mut self, req: PlayRequest, svc: &mut Services, ctx: &egui::Context) {
        self.prefs = TorrentPlaybackPrefs::default();
        // This also drops a late answer for the release before.
        self.release_prefs = req.source.plugin().and_then(|play| plugin::look_up_prefs(svc, play));

        if let Some(hash) = req.source.torrent_hash() {
            self.prefs = svc
                .db
                .as_ref()
                .and_then(|db| db_block_on(db.get_torrent_prefs(hash)).ok().flatten())
                .unwrap_or_default();
        }

        self.sub_scale = 1.0;
        self.sub_delay = 0.0;
        // A late answer would be of the title before.
        self.details = None;
        self.activity.poke(ctx.input(|i| i.time));
        let device = crate::platform::device(ctx);
        device.keep_screen_on(true);
        device.set_orientation(Orientation::Landscape);

        self.begin_load(
            svc,
            ctx,
            LoadSpec { card: req.card, title: req.title, source: req.source, backdrop_path: req.backdrop_path },
        );

        match req.origin {
            PlayOrigin::Page => {}
            PlayOrigin::Card => self.look_up_card(svc),
        }
    }

    /// Saves progress and stops. Returns the source it stopped on, with the
    /// timecodes just saved.
    pub(crate) fn stop(&mut self, svc: &mut Services, ctx: &egui::Context) -> Option<Played> {
        let saved = self.save_progress(svc, true);
        self.leave_plugin_file(svc);
        self.plugin_events = None;
        stop_player(svc);

        self.abort_wait();
        self.skip_state.reset();
        let played = self.phase.take().map(|phase| Played { source: phase.into_source(), saved });
        self.popup = Popup::None;

        if self.is_volume_dirty {
            svc.persist();
            self.is_volume_dirty = false;
        }

        self.window.set(ctx, Stage::Windowed);
        let device = crate::platform::device(ctx);
        device.keep_screen_on(false);
        device.set_orientation(Orientation::Free);
        self.session.clear(ctx);
        self.sleep = SleepTimer::default();

        played
    }

    /// Pause without toggling (the app went to the background).
    pub(crate) fn pause(&mut self, svc: &Services) {
        let is_playing = matches!(&self.phase, Some(PlayerPhase::Playing(state)) if !state.is_paused);
        if is_playing {
            self.toggle(svc);
        }
    }

    fn resume(&mut self, svc: &Services) {
        let is_paused = matches!(&self.phase, Some(PlayerPhase::Playing(state)) if state.is_paused);
        if is_paused {
            self.toggle(svc);
        }
    }

    /// Transport control from outside the player UI.
    pub(crate) fn apply(&mut self, command: MediaCommand, svc: &mut Services, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);

        match command {
            MediaCommand::Play => self.resume(svc),
            MediaCommand::Pause | MediaCommand::Stop => self.pause(svc),
            MediaCommand::PlayPause => self.toggle(svc),
            MediaCommand::SeekTo(secs) => self.seek_abs(svc, secs),
            MediaCommand::SeekBy(secs) => self.seek_rel(svc, secs, now),
            MediaCommand::Next => self.next_file(svc, ctx),
            MediaCommand::Previous => self.prev_file(svc, ctx),
        }

        if pauses(command) {
            self.focus_play_from_remote(ctx);
        }

        self.activity.poke(now);
    }

    fn focus_play_from_remote(&mut self, ctx: &egui::Context) {
        if crate::platform::profile(ctx).is_directional() {
            self.is_play_focus_pending = true;
        }
    }

    /// Video with nothing of the app's chrome around it: fullscreen or floating.
    /// Where the OS owns the window the player always fills it.
    #[must_use]
    pub(crate) fn fills_screen(&self, profile: crate::platform::Profile) -> bool {
        if !profile.is_desktop_window() {
            return true;
        }

        self.window.stage() != Stage::Windowed
    }

    /// The window spans the screen edge to edge, with no outline or resize grips.
    #[must_use]
    pub(crate) fn is_fullscreen(&self) -> bool {
        self.window.stage() == Stage::Fullscreen
    }

    pub(crate) fn tick(&mut self, svc: &mut Services, ctx: &egui::Context) {
        self.window.sync(ctx);
        self.poll_details();
        self.poll_buffering(svc);
        self.poll_preparing(svc);

        let is_playing = matches!(&self.phase, Some(PlayerPhase::Playing(state)) if !state.is_paused);
        let has_run_out = self.sleep.count(is_playing, Instant::now());
        if self.sleep.is_on() {
            // The countdown runs here, which needs frames even while nothing on screen changes.
            ctx.request_repaint_after(SLEEP_TICK);
        }

        let Some(PlayerPhase::Playing(state)) = &mut self.phase else { return };

        let Some(player) = &svc.player else { return };

        let mut snapshot = player.snapshot();
        // Logged on every change: the player may fall back to software mid-stream.
        let decoder = player.video_decoder();
        if decoder.is_some() && decoder != state.decoder {
            if let Some(cinebox_player::VideoDecoder { hwdec, codec, pixel_format }) = &decoder {
                info!(%hwdec, %codec, %pixel_format, "video decoder");
            }

            state.decoder = decoder;
        }

        let is_live = state.is_live();
        state.is_paused = snapshot.paused;
        state.time = state.clock(&snapshot);
        // The length of a live stream only grows, so it says nothing about an end.
        state.duration = if is_live { 0.0 } else { snapshot.duration };
        state.is_muted = snapshot.muted;
        state.volume = snapshot.volume;
        state.video_size = snapshot.video_size;
        state.subtitle = snapshot.subtitle.take();

        if self.sleep.wakes(snapshot.paused) {
            crate::platform::device(ctx).keep_screen_on(true);
        }

        let had_error = state.error.is_some();

        if let Some(failure) = &snapshot.failure
            && state.error.is_none()
        {
            warn!(?failure, "playback failed");
            state.error = Some(failure_message(failure));
        }

        let has_started = state.has_started(&snapshot);
        let has_direct_link = state.is_youtube() || state.is_plugin();
        let is_waiting = has_direct_link && state.error.is_none() && !has_started;
        let is_stalled = is_waiting && state.loaded_at.elapsed() > STREAM_STALL;

        if is_stalled {
            warn!("http stream did not start");
            state.error = Some(t!("player.stream_stalled").into_owned());
        }

        state.fail_if_broken_off(&snapshot);

        let has_tail = snapshot.duration > 1.0 && !is_live;
        let is_restart_due = has_tail && state.track_tail(snapshot.time, snapshot.duration);
        // mpv also stops, at its end, on a stream that broke off mid-file: only an end in the tail finishes it.
        let is_in_tail = snapshot.time >= finished_tail(snapshot.duration);
        let is_finished = snapshot.eof && is_in_tail && state.has_played_before_tail;
        let can_go_next = is_finished && svc.settings.player.auto_next && state.has_next();
        let is_sleep_due = has_run_out || (is_finished && self.sleep.waits_for_end());
        let has_position = has_started || !state.is_plugin();

        let has_just_failed = state.error.is_some() && !had_error;
        if has_just_failed && self.refresh_link(svc) {
            return;
        }

        if is_stalled {
            stop_player(svc);
        }

        if has_started {
            self.follow_plugin(svc);
        }

        if is_restart_due {
            self.seek_abs(svc, 0.0);
        }

        if let Some(Err(error)) = self.viewed_job.take() {
            warn!(%error, "failed to mark the file viewed in TorrServer");
        }

        if has_position {
            self.save_progress(svc, false);
        }

        if is_sleep_due {
            self.fall_asleep(svc, ctx);
        }

        // Asked after the timer fired: its pause keeps the next file back until playback resumes.
        if can_go_next && !self.sleep.holds_next() {
            self.next_file(svc, ctx);
        }

        // Read again: a jump to the next file above replaced the state.
        if let Some(PlayerPhase::Playing(playing)) = &self.phase {
            self.session.publish(svc, playing, ctx);
        }
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) -> Option<NavAction> {
        let now = ui.input(|i| i.time);
        self.update_activity(ui, now);
        self.handle_keys(ui, svc);

        let video = ui.available_rect_before_wrap();

        match &self.phase {
            None => {
                ui.painter().rect_filled(video, 0.0, theme.video_bg);
                ui.label(RichText::new(t!("common.loading").as_ref()).color(theme.muted));
                None
            }
            Some(PlayerPhase::Buffering(_)) => self.buffering_ui(ui, svc, theme, video),
            Some(PlayerPhase::Preparing(_)) => self.preparing_ui(ui, svc, theme),
            Some(PlayerPhase::Playing(_)) => self.playing_ui(ui, svc, theme, video),
        }
    }
}

/// What one frame of playback draws, copied out of [`PlayerState`].
#[expect(clippy::struct_excessive_bools, reason = "independent facts about the stream, copied one by one")]
struct PlayingView {
    title: String,
    error: Option<String>,
    time: f64,
    duration: f64,
    is_live: bool,
    is_paused: bool,
    is_muted: bool,
    volume: f64,
    video_size: Option<[u32; 2]>,
    subtitle: Option<String>,
    file_count: usize,
    file_index: usize,
    has_next: bool,
    skip_target: Option<skip::SkipTarget>,
}

impl From<&PlayerState> for PlayingView {
    fn from(state: &PlayerState) -> Self {
        Self {
            title: state.title.clone(),
            error: state.error.clone(),
            time: state.time,
            duration: state.duration,
            is_live: state.is_live(),
            is_paused: state.is_paused,
            is_muted: state.is_muted,
            volume: state.volume,
            video_size: state.video_size,
            subtitle: state.subtitle.clone(),
            file_count: state.files().len(),
            file_index: state.file_index(),
            has_next: state.has_next(),
            skip_target: state.skip_target(),
        }
    }
}

impl PlayingView {
    fn playhead(&self) -> skip::Playhead {
        skip::Playhead { time_secs: self.time, duration_secs: self.duration, is_paused: self.is_paused }
    }
}

/// What a click on the video asks for.
#[derive(Debug, Default)]
struct VideoClick {
    seek_by: Option<f64>,
    is_pause_toggled: bool,
    is_fullscreen_toggled: bool,
}

impl PlayerScreen {
    fn buffering_ui(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme, video: Rect) -> Option<NavAction> {
        let Some(PlayerPhase::Buffering(state)) = &self.phase else { return None };

        let (rect, _) = ui.allocate_exact_size(video.size(), Sense::hover());
        buffering::paint(ui, rect, svc, theme, state);
        let is_back_clicked = !self.is_floating(ui.ctx()) && overlay::header(ui.ctx(), theme, rect, &state.title, 1.0);

        is_back_clicked.then_some(NavAction::GoBack)
    }

    fn playing_ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme, video: Rect) -> Option<NavAction> {
        let Some(PlayerPhase::Playing(state)) = &self.phase else { return None };

        let view = PlayingView::from(state);
        let now = ui.input(|i| i.time);
        let ctx = ui.ctx().clone();
        let was_popup_open = self.popup != Popup::None;

        let (rect, _) = ui.allocate_exact_size(video.size(), Sense::hover());
        let response = ui.interact(rect, input::video_id(), Sense::click());

        let has_failure_page = self.has_plugin_page(&ctx);
        if has_failure_page {
            // So that the D-pad gets to the button.
            response.surrender_focus();
        } else if self.dpad_video_focus(ui, &response, was_popup_open, now) {
            self.is_play_focus_pending = true;
        }

        let failure = view.error.as_deref();
        if let Some(error) = failure.filter(|_| has_failure_page) {
            let mut page = ui.new_child(UiBuilder::new().max_rect(rect));
            let choice = plugin::failure_page(&mut page, theme, error);
            if choice == Some(ErrorChoice::Retry) {
                self.renew_link(svc);
                ctx.request_repaint();
                return None;
            }
        } else if let Some(error) = failure {
            ui.painter().rect_filled(rect, 0.0, theme.video_bg);
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, error, theme.ui_font(theme.text_body), theme.err);
        } else {
            let frame = VideoFrame {
                scale: self.prefs.scale,
                size: view.video_size,
                subtitle: view.subtitle.as_deref(),
                subtitle_scale: self.sub_scale,
                background: theme.video_bg,
                subtitle_fill: theme.subtitle_fill,
                subtitle_outline: theme.subtitle_outline,
            };
            paint_video(ui, rect, svc.player.clone(), &mut self.video_cb, &frame);

            let look = Look { svc, theme };
            if let Some(PlayerPhase::Playing(opening)) = &self.phase
                && opening.is_opening()
            {
                let mut page = ui.new_child(UiBuilder::new().max_rect(rect));
                preparing::paint_opening(&mut page, look, opening);
            }
        }

        // The OS draws the floating window's buttons and takes its taps; an
        // armed skip still jumps past the intro.
        if is_os_floating(&ctx) {
            self.tick_skip(svc, &ctx, &view, now);
            return None;
        }

        let alpha = self.activity.visual_t(now);
        if self.window.stage() == Stage::Floating {
            let look = floating::FloatingView { video: rect, is_live: view.is_live, is_paused: view.is_paused, alpha };
            let floating = floating::controls(ui, theme, &look);
            self.apply_floating(svc, &ctx, &view, &floating);

            hide_resting_cursor(&ctx, rect, alpha);
            repaint_chrome(&ctx, alpha);
            return None;
        }

        let is_video_clicked = view.error.is_none() && !was_popup_open && response.clicked();
        let is_touch = crate::platform::profile(&ctx).is_handheld();
        let click = match (is_touch, is_video_clicked) {
            (true, _) => self.touch_click(&ctx, &response, rect, is_video_clicked),
            (false, _) => self.video_click(&ctx, &response, is_video_clicked),
        };

        if was_popup_open {
            self.activity.poke(now);
        }

        if let Some(run) = self.taps.run {
            overlay::seek_run(ui, theme, rect, run, now);
        }

        let is_back_clicked = overlay::header(&ctx, theme, rect, &view.title, alpha);

        let footer_view = self.footer_view(&view, svc, &ctx);
        let footer = overlay::footer(&ctx, theme, rect, &footer_view, alpha);
        if std::mem::take(&mut self.is_play_focus_pending) {
            ctx.memory_mut(|mem| mem.request_focus(footer.play_id));
        }

        let focused = ctx.memory(egui::Memory::focused);
        self.has_controls_focus = focused.is_some_and(|id| id != input::video_id());

        self.popups(&ctx, svc, theme, &footer);
        self.tick_skip(svc, &ctx, &view, now);

        // On touch the banner keeps clear of the whole footer, whose buttons a finger aims at.
        let floor = if is_touch { footer.rect } else { footer.seek_rect };
        let sleep_left = self.sleep.left(view.playhead(), self.prefs.speed);
        let banners = [skip_overlay::banner(&self.skip_state, now), sleep_overlay::banner(sleep_left, view.is_paused)];
        let [skip, sleep] = banner::show(&ctx, theme, banner::Place { video: rect, floor }, banners);
        self.answer_skip_banner(svc, &ctx, &view, &skip);
        self.answer_sleep_banner(svc, &ctx, &sleep);
        self.apply_footer(svc, &ctx, &footer, &click);

        // Last, so that it wins over the pointing hand of the clickable video.
        hide_resting_cursor(&ctx, rect, alpha);
        repaint_chrome(&ctx, alpha);

        is_back_clicked.then_some(NavAction::GoBack)
    }

    /// The video is all the window shows: the OS's floating window or the desktop's.
    fn is_floating(&self, ctx: &egui::Context) -> bool {
        self.window.stage() == Stage::Floating || is_os_floating(ctx)
    }

    /// An armed skip still jumps past the intro; its banner has no room here.
    fn apply_floating(
        &mut self,
        svc: &mut Services,
        ctx: &egui::Context,
        view: &PlayingView,
        out: &floating::FloatingOut,
    ) {
        let now = ctx.input(|i| i.time);
        self.tick_skip(svc, ctx, view, now);

        if out.is_pause_toggled {
            self.toggle(svc);
        }

        if let Some(delta) = out.seek_rel {
            self.seek_rel(svc, delta, now);
        }

        if out.is_back_clicked {
            self.window.set(ctx, Stage::Windowed);
        }
    }

    fn video_click(&mut self, ctx: &egui::Context, response: &egui::Response, is_clicked: bool) -> VideoClick {
        let is_remote_ok = is_clicked && response.interact_pointer_pos().is_none();
        if is_remote_ok {
            self.focus_play_from_remote(ctx);
            return VideoClick { is_pause_toggled: true, ..VideoClick::default() };
        }

        let now = ctx.input(|i| i.time);
        let action = self.mouse_click(ctx, now, is_clicked);

        match action {
            None => VideoClick::default(),
            Some(input::ClickAction::Pause) => VideoClick { is_pause_toggled: true, ..VideoClick::default() },
            Some(input::ClickAction::Fullscreen) => VideoClick { is_fullscreen_toggled: true, ..VideoClick::default() },
        }
    }

    /// On touch: a tap toggles the controls once a double tap is ruled out,
    /// and a double tap on a side seeks.
    fn touch_click(&mut self, ctx: &egui::Context, response: &egui::Response, rect: Rect, is_tap: bool) -> VideoClick {
        let now = ctx.input(|i| i.time);
        let pos = response.interact_pointer_pos().filter(|_| is_tap);
        let tap_x = pos.map(|pos| ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0));
        let seek_by = self.video_tap(ctx, now, tap_x);

        VideoClick { seek_by, ..VideoClick::default() }
    }

    fn footer_view(&self, view: &PlayingView, svc: &Services, ctx: &egui::Context) -> FooterView {
        let profile = crate::platform::profile(ctx);
        let now = ctx.input(|i| i.time);

        FooterView {
            time: view.time,
            duration: view.duration,
            is_live: view.is_live,
            is_paused: view.is_paused,
            is_muted: view.is_muted,
            volume: view.volume,
            // In hand the device's own keys set the volume.
            has_volume_control: svc.player_features().volume && !profile.is_handheld(),
            is_touch: profile.is_handheld(),
            file_count: view.file_count,
            file_index: view.file_index,
            has_next: view.has_next,
            is_fullscreen: self.is_fullscreen(),
            has_window_stages: profile.is_desktop_window(),
            is_directional: profile.is_directional(),
            seek_mark: self.seek_mark.and_then(|mark| mark.shown(now)),
            is_sleep_on: self.sleep.is_on(),
        }
    }

    fn tick_skip(&mut self, svc: &mut Services, ctx: &egui::Context, view: &PlayingView, now: f64) {
        if let Some(Err(error)) = self.skip_save_job.take() {
            warn!(%error, "failed to save the skip choice");
        }

        if view.is_live {
            return;
        }

        if let Some(target) = self.skip_state.tick(now, view.playhead(), view.skip_target, svc) {
            self.skip_or_next(svc, ctx, target, view);
        }
    }

    fn answer_skip_banner(
        &mut self,
        svc: &mut Services,
        ctx: &egui::Context,
        view: &PlayingView,
        out: &banner::BannerOut,
    ) {
        if out.is_action_clicked
            && let Some((target, ty)) = self.skip_state.on_skip(view.duration)
        {
            self.skip_or_next(svc, ctx, target, view);
            self.save_skip_choice(svc, view, ty, true);
        }

        if out.is_cancel_clicked
            && let Some(ty) = self.skip_state.on_cancel()
        {
            self.save_skip_choice(svc, view, ty, false);
        }
    }

    fn answer_sleep_banner(&mut self, svc: &mut Services, ctx: &egui::Context, out: &banner::BannerOut) {
        if out.is_cancel_clicked {
            self.sleep.set(sleep::SleepChoice::Off);
        }

        if out.is_action_clicked {
            self.fall_asleep(svc, ctx);
        }
    }

    /// The sleep timer ran out: pause, and let the screen go dark until playback resumes.
    fn fall_asleep(&mut self, svc: &mut Services, ctx: &egui::Context) {
        self.sleep.fire();
        self.pause(svc);
        self.popup = Popup::None;
        self.save_progress(svc, true);
        crate::platform::device(ctx).keep_screen_on(false);
    }

    fn save_skip_choice(&mut self, svc: &Services, view: &PlayingView, ty: SegmentType, is_armed: bool) {
        let Some(target) = view.skip_target else { return };

        let Some(db) = svc.db.clone() else { return };

        let job = jobs::save_skip_choice(db, target.kind, target.tmdb_id, ty, is_armed);
        self.skip_save_job.request(job);
    }

    fn apply_footer(&mut self, svc: &mut Services, ctx: &egui::Context, footer: &FooterOut, click: &VideoClick) {
        if let Some(to) = footer.seek_to {
            self.seek_abs(svc, to);
        }

        if let Some(delta) = footer.seek_rel.or(click.seek_by) {
            let now = ctx.input(|i| i.time);
            self.seek_rel(svc, delta, now);
        }

        if footer.is_pause_toggled || click.is_pause_toggled {
            self.toggle(svc);
        }

        if footer.is_prev_clicked {
            self.prev_file(svc, ctx);
        }

        if footer.is_next_clicked {
            self.next_file(svc, ctx);
        }

        if footer.is_playlist_clicked {
            self.toggle_popup(Popup::Playlist);
        }

        if footer.is_sleep_clicked {
            self.toggle_popup(Popup::Sleep);
        }

        if footer.is_settings_clicked {
            self.toggle_popup(Popup::Settings(settings_popup::Page::Root));
        }

        if footer.is_volume_clicked {
            self.toggle_mute(svc);
        }

        if footer.is_fullscreen_clicked || click.is_fullscreen_toggled {
            let next = if self.is_fullscreen() { Stage::Windowed } else { Stage::Fullscreen };
            self.window.set(ctx, next);
        }

        if footer.is_floating_clicked {
            self.popup = Popup::None;
            self.window.set(ctx, Stage::Floating);
        }

        if footer.is_volume_hovered && self.popup == Popup::None {
            self.popup = Popup::Volume;
        }
    }

    fn popups(&mut self, ctx: &egui::Context, svc: &mut Services, theme: &Theme, footer: &FooterOut) {
        match self.popup {
            Popup::None => {}
            Popup::Settings(_) => self.settings_popup(ctx, svc, theme, footer.settings_rect),
            Popup::Playlist => self.playlist_popup(ctx, svc, theme, footer.playlist_rect),
            Popup::Volume => self.volume_popup(ctx, svc, theme, footer.volume_rect),
            Popup::Sleep => self.sleep_popup(ctx, theme, footer.sleep_rect),
        }
    }

    fn settings_popup(&mut self, ctx: &egui::Context, svc: &mut Services, theme: &Theme, anchor: Rect) {
        let Popup::Settings(page) = self.popup else {
            return;
        };

        let tracks = player_tracks(svc);
        let view = settings_popup::View {
            page,
            features: svc.player_features(),
            tracks: &tracks,
            prefs: self.prefs,
            sub_scale: self.sub_scale,
            sub_delay: self.sub_delay,
            left: self.settings_left,
            quality: self.quality_choice(),
        };

        let mut out = settings_popup::Out::default();
        let fly = if crate::platform::profile(ctx).is_handheld() {
            let sheet = flyout::Placement { id: "player-settings-sheet", anchor, width: SETTINGS_SHEET_W };
            overlay::side_sheet(ctx, theme, sheet, |ui, theme| {
                crate::widgets::scroll::vertical(ui, "player-settings-sheet-scroll", |ui| {
                    out = settings_popup::paint(ui, theme, &view);
                });
            })
        } else {
            let placement = flyout::Placement { id: "player-settings-flyout", anchor, width: 280.0 };
            flyout::show(ctx, theme, placement, |ui, theme| {
                out = settings_popup::paint(ui, theme, &view);
            })
        };

        if let Some(next) = out.page {
            self.turn_settings_page(page, next);
        }

        let mut is_dirty = false;

        if let Some(scale) = out.scale {
            self.prefs.scale = scale;
            with_player(svc, |player| {
                log_player("set_scale", player.set_scale(scale));
            });
            is_dirty = true;
        }

        if let Some(speed) = out.speed {
            self.prefs.speed = speed;
            with_player(svc, |player| {
                log_player("set_speed", player.set_speed(speed));
            });
            is_dirty = true;
        }

        if let Some(id) = out.audio {
            self.prefs.aid = id;
            with_player(svc, |player| {
                log_player("select_audio", player.select_audio(id));
            });
            is_dirty = true;
        }

        if let Some(pick) = out.sub {
            let track = pick.track_id();
            self.prefs.sid = track.unwrap_or(0);
            with_player(svc, |player| {
                log_player("select_subtitle", player.select_subtitle(track));
            });
            is_dirty = true;
        }

        if let Some(scale) = out.sub_scale {
            self.sub_scale = scale;
            with_player(svc, |player| {
                log_player("set_subtitle_scale", player.set_subtitle_scale(scale));
            });
        }

        if let Some(delay) = out.sub_delay {
            self.sub_delay = delay;
            with_player(svc, |player| {
                log_player("set_subtitle_delay", player.set_subtitle_delay(delay));
            });
        }

        if let Some(pick) = out.quality {
            self.choose_quality(svc, pick.into_id());
        }

        if is_dirty {
            self.save_prefs(svc);
        }

        if fly.dismissed {
            self.popup = Popup::None;
        }
    }

    fn playlist_popup(&mut self, ctx: &egui::Context, svc: &mut Services, theme: &Theme, anchor: Rect) {
        let mut jump = None;
        let look = Look { svc, theme };

        let dismissed = {
            let Some(PlayerPhase::Playing(state)) = &self.phase else {
                return;
            };
            let (files, current) = (state.files(), state.file_index());
            let playlist = playlist_popup::Playlist { files, current, list: &mut self.playlist };

            let fly = if crate::platform::profile(ctx).is_handheld() {
                let sheet = flyout::Placement { id: "player-playlist-sheet", anchor, width: PLAYLIST_SHEET_W };
                overlay::side_sheet(ctx, theme, sheet, |ui, _| jump = playlist_popup::paint(ui, look, playlist))
            } else {
                let placement = flyout::Placement { id: "player-playlist-flyout", anchor, width: 380.0 };
                flyout::show(ctx, theme, placement, |ui, _| jump = playlist_popup::paint(ui, look, playlist))
            };

            fly.dismissed
        };

        if let Some(index) = jump {
            self.popup = Popup::None;
            self.jump_to_file(svc, ctx, index);
            return;
        }

        if dismissed {
            self.popup = Popup::None;
        }
    }

    fn volume_popup(&mut self, ctx: &egui::Context, svc: &mut Services, theme: &Theme, anchor: Rect) {
        let mut level = svc.settings.player.volume;
        let mut has_changed = false;

        let placement = flyout::Placement { id: "player-volume-flyout", anchor, width: volume::WIDTH };
        let fly = flyout::show(ctx, theme, placement, |ui, theme| {
            has_changed = volume::slider(ui, theme, &mut level);
        });

        if has_changed {
            let level = level.clamp(0.0, 100.0);
            svc.settings.player.volume = level;
            with_player(svc, |player| {
                log_player("set_volume", player.set_volume(level));
            });
            self.is_volume_dirty = true;
        }

        let pointer = ctx.pointer_latest_pos();
        let is_over = pointer.is_some_and(|pos| fly.rect.expand(8.0).contains(pos) || anchor.expand(8.0).contains(pos));

        if is_over {
            return;
        }

        self.popup = Popup::None;

        if self.is_volume_dirty {
            svc.persist();
            self.is_volume_dirty = false;
        }
    }

    fn sleep_popup(&mut self, ctx: &egui::Context, theme: &Theme, anchor: Rect) {
        let Some(PlayerPhase::Playing(state)) = &self.phase else { return };

        let playhead = state.playhead();
        let speed = self.prefs.speed;
        let view = sleep_overlay::MenuView {
            choice: self.sleep.choice(),
            left: self.sleep.left(playhead, speed),
            file_left: sleep::file_left(playhead, speed),
        };

        let mut clicked = None;
        let fly = if crate::platform::profile(ctx).is_handheld() {
            let sheet = flyout::Placement { id: "player-sleep-sheet", anchor, width: SLEEP_SHEET_W };
            overlay::side_sheet(ctx, theme, sheet, |ui, theme| {
                crate::widgets::scroll::vertical(ui, "player-sleep-sheet-scroll", |ui| {
                    clicked = sleep_overlay::menu(ui, theme, view);
                });
            })
        } else {
            let placement = flyout::Placement { id: "player-sleep-flyout", anchor, width: SLEEP_FLYOUT_W };
            flyout::show(ctx, theme, placement, |ui, theme| {
                clicked = sleep_overlay::menu(ui, theme, view);
            })
        };

        if let Some(choice) = clicked {
            self.sleep.set(choice);
            self.popup = Popup::None;
            return;
        }

        if fly.dismissed {
            self.popup = Popup::None;
        }
    }

    fn toggle_popup(&mut self, popup: Popup) {
        let is_same = std::mem::discriminant(&self.popup) == std::mem::discriminant(&popup);
        if is_same {
            self.popup = Popup::None;
            return;
        }

        if matches!(popup, Popup::Playlist) {
            self.playlist.open();
        }

        self.settings_left = None;
        self.popup = popup;
    }

    fn turn_settings_page(&mut self, from: settings_popup::Page, to: settings_popup::Page) {
        self.settings_left = Some(from);
        self.popup = Popup::Settings(to);
    }
}

/// A start point this close to the end means the file was watched to it.
const FINISHED_TAIL_SECS: f64 = 30.0;

/// Resumes this close to the start keep the stock head preload: its window
/// usually reaches the seek target, and a dedicated mid-file wait isn't worth it.
const RESUME_PRELOAD_MIN_SECS: f64 = 60.0;
const STREAM_STALL: Duration = Duration::from_secs(20);
/// How often the shown chrome repaints to keep its clock moving.
const CHROME_TICK: Duration = Duration::from_millis(120);
/// How often the frames go on while the sleep timer counts down.
const SLEEP_TICK: Duration = Duration::from_secs(1);
/// Content widths of the settings, playlist and sleep timer sheets in hand.
const SETTINGS_SHEET_W: f32 = 320.0;
const PLAYLIST_SHEET_W: f32 = 380.0;
const SLEEP_SHEET_W: f32 = 280.0;
/// Content width of the sleep timer flyout.
const SLEEP_FLYOUT_W: f32 = 240.0;

/// Where a file of `duration` seconds counts as watched to its end.
fn finished_tail(duration: f64) -> f64 {
    duration - FINISHED_TAIL_SECS.min(duration / 10.0)
}

/// The player can report `duration == 0` while the clock already advances.
fn http_stream_started(time: f64, duration: f64) -> bool {
    if time > 0.0 {
        return true;
    }

    duration > 0.0
}

/// Approximate byte offset of `resume_at`, assuming constant bitrate.
///
/// `None` for fresh starts or when TMDB gave no runtime. The caller then
/// falls back to the stock head preload.
fn resume_bytes_for_file(file: &TorrentFileRow, resume_at: f64) -> Option<u64> {
    if resume_at <= RESUME_PRELOAD_MIN_SECS {
        return None;
    }

    if file.length == 0 {
        return None;
    }

    let mins = file.runtime_minutes.filter(|mins| *mins > 0)?;
    let duration = f64::from(mins) * 60.0;
    let share = (resume_at / duration).clamp(0.0, 0.99);

    Some(share_of_length(file.length, share))
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "an estimate: `share` is below 1, so the offset stays inside the file, which `f64` measures closely enough"
)]
fn share_of_length(length: u64, share: f64) -> u64 {
    (share * length as f64) as u64
}

struct LoadMedia {
    url: String,
    headers: Vec<String>,
    audio: Option<String>,
    proxy: Option<String>,
    start: f64,
    kind: StreamKind,
    subtitles: Vec<SubtitleFile>,
}

fn stream_proxy(svc: &Services) -> Option<String> {
    let net = jobs::net_config(&svc.settings);
    let proxy = cinebox_net::http_proxy_url(&net);
    if net.use_system_proxy && proxy.is_none() {
        warn!("system proxy is on but no http proxy url was found for the player");
    }

    proxy
}

fn load_args(state: &PlayerState, svc: &Services) -> Result<LoadMedia, String> {
    match &state.source {
        PlaySource::Youtube { video_url, audio_url, http_header_fields } => {
            let proxy = stream_proxy(svc);
            tracing::debug!(has_proxy = proxy.is_some(), "youtube load");

            Ok(LoadMedia {
                url: video_url.clone(),
                headers: http_header_fields.clone(),
                audio: audio_url.clone(),
                proxy,
                start: 0.0,
                kind: StreamKind::default(),
                subtitles: Vec::new(),
            })
        }
        PlaySource::Torrent { hash, files, file_index, .. } => {
            let Some(file) = files.get(*file_index) else {
                return Err(t!("common.failed").into_owned());
            };

            let base = svc.settings.torrserver.url.as_str();
            let path = file.path.as_str();
            let file_id = file.id;
            let flag = cinebox_torrserver::StreamFlag::Play;

            let url = match cinebox_torrserver::stream_url(base, path, hash, file_id, flag) {
                Ok(url) => url,
                Err(error) => return Err(stream_error(error)),
            };

            let user = svc.settings.torrserver.username.as_str();
            let pass = svc.settings.torrserver.password.expose();
            let auth = cinebox_torrserver::basic_auth_header(user, pass);

            Ok(LoadMedia {
                url,
                headers: auth.into_iter().collect(),
                audio: None,
                proxy: None,
                start: state.time,
                kind: StreamKind::default(),
                subtitles: Vec::new(),
            })
        }
        PlaySource::Plugin(play) => {
            let load = plugin::load_media(svc, play, state.time);
            load.ok_or_else(|| t!("common.failed").into_owned())
        }
    }
}

impl PlayerScreen {
    /// Cancels an in-flight wait, if any.
    ///
    /// Dropping or overwriting `self.phase` alone does not stop the
    /// background task, only an explicit `abort()` does. Call this before
    /// leaving `Buffering` or `Preparing` so a stale wait doesn't go on.
    fn abort_wait(&mut self) {
        match &mut self.phase {
            Some(PlayerPhase::Buffering(buffering)) => buffering.job.abort(),
            Some(PlayerPhase::Preparing(preparing)) => preparing.abort(),
            Some(PlayerPhase::Playing(_)) | None => {}
        }
    }

    /// The one load path: resolves the file, optionally waits for preload.
    fn begin_load(&mut self, svc: &mut Services, ctx: &egui::Context, spec: LoadSpec) {
        self.popup = Popup::None;
        self.activity.poke(ctx.input(|i| i.time));
        self.abort_wait();
        self.skip_state.reset();
        self.clicks = input::Clicks::default();
        self.taps = input::Taps::default();
        self.seek_mark = None;
        self.plugin_watch = PluginWatch::default();

        let is_link_missing = spec.source.plugin().is_some_and(|play| play.stream.is_none());
        if is_link_missing {
            self.prepare(svc, spec, None);
            return;
        }

        let has_direct_link = spec.source.is_youtube() || spec.source.plugin().is_some();
        let can_skip_preload = has_direct_link || !svc.settings.torrserver.wait_preload;
        if can_skip_preload {
            self.phase = Some(PlayerPhase::Playing(PlayerState::from_spec(&spec)));
            self.load_current(svc);
            return;
        }

        stop_player(svc);

        let (path, file_id, resume_bytes, hash_owned) = {
            let files = spec.source.files();
            let Some(file) = files.get(spec.source.file_index()) else {
                return;
            };

            let Some(hash) = spec.source.torrent_hash() else {
                return;
            };

            let resume_bytes = resume_bytes_for_file(file, spec.source.start_seconds());

            (file.path.clone(), file.id, resume_bytes, hash.to_owned())
        };

        let meter = PreloadMeter::new();
        let mut job: Bind<(), JobError> = Bind::new(true);
        job.set_abort(true);

        let torr = jobs::TorrCtx::from(&svc.settings);
        let live = meter.clone();
        let repaint = ctx.clone();

        job.request(async move {
            let file = jobs::StreamFile { path, hash: hash_owned, id: file_id, resume_bytes };

            jobs::wait_stream(torr, file, move |event| {
                live.on_event(event);
                repaint.request_repaint();
            })
            .await
        });

        let PlaySource::Torrent { hash, files, file_index, start } = spec.source else {
            return;
        };

        self.phase = Some(PlayerPhase::Buffering(Buffering {
            card: spec.card,
            title: spec.title,
            backdrop_path: spec.backdrop_path,
            hash,
            files,
            file_index,
            resume_at: start,
            meter,
            job,
        }));
    }

    fn poll_buffering(&mut self, svc: &mut Services) {
        let result = {
            let Some(PlayerPhase::Buffering(state)) = &mut self.phase else {
                return;
            };

            match state.job.read() {
                None => return,
                Some(Ok(())) => Ok(()),
                Some(Err(error)) => Err(UserError::from(error).summary()),
            }
        };

        let Some(PlayerPhase::Buffering(buffered)) = self.phase.take() else {
            return;
        };

        let mut state = PlayerState::from_spec(&LoadSpec {
            card: buffered.card,
            title: buffered.title,
            source: PlaySource::Torrent {
                hash: buffered.hash,
                files: buffered.files,
                file_index: buffered.file_index,
                start: buffered.resume_at,
            },
            backdrop_path: buffered.backdrop_path,
        });

        if let Err(error) = result {
            state.error = Some(error);
        }

        let has_failed = state.error.is_some();
        self.phase = Some(PlayerPhase::Playing(state));

        if !has_failed {
            self.load_current(svc);
        }
    }

    fn load_current(&mut self, svc: &mut Services) {
        let prefs = self.prefs;
        let sub_scale = self.sub_scale;
        let sub_delay = self.sub_delay;
        let volume = svc.settings.player.volume;

        let Some(PlayerPhase::Playing(state)) = &mut self.phase else {
            return;
        };

        let Some(player) = svc.player.clone() else {
            state.error = Some(t!("player.player_unavailable").into_owned());
            return;
        };

        let is_youtube = state.is_youtube();
        let load = match load_args(state, svc) {
            Ok(load) => load,
            Err(error) => {
                state.error = Some(error);
                return;
            }
        };

        let media = Media {
            url: &load.url,
            headers: &load.headers,
            audio_url: load.audio.as_deref(),
            http_proxy: load.proxy.as_deref(),
            start_seconds: load.start,
            loudnorm: svc.settings.player.loudnorm,
            decoding: decoding(&svc.settings.player),
            kind: load.kind,
            subtitles: &load.subtitles,
        };

        if let Err(error) = player.load(&media) {
            state.error = Some(error.to_string());
            return;
        }

        state.error = None;

        log_player("set_scale", player.set_scale(prefs.scale));
        log_player("set_speed", player.set_speed(prefs.speed));
        log_player("set_volume", player.set_volume(volume));
        log_player("set_subtitle_scale", player.set_subtitle_scale(sub_scale));
        log_player("set_subtitle_delay", player.set_subtitle_delay(sub_delay));

        if is_youtube {
            return;
        }

        if prefs.aid > 0 {
            log_player("select_audio", player.select_audio(prefs.aid));
        }

        if prefs.sid > 0 {
            log_player("select_subtitle", player.select_subtitle(Some(prefs.sid)));
        } else if prefs.sid == 0 {
            log_player("select_subtitle", player.select_subtitle(None));
        }
    }

    fn next_file(&mut self, svc: &mut Services, ctx: &egui::Context) {
        let index = {
            let Some(PlayerPhase::Playing(state)) = &self.phase else {
                return;
            };
            if !state.has_next() {
                return;
            }

            state.file_index() + 1
        };

        self.jump_to_file(svc, ctx, index);
    }

    fn prev_file(&mut self, svc: &mut Services, ctx: &egui::Context) {
        let index = {
            let Some(PlayerPhase::Playing(state)) = &self.phase else {
                return;
            };
            let Some(index) = state.file_index().checked_sub(1) else {
                return;
            };

            index
        };

        self.jump_to_file(svc, ctx, index);
    }

    fn jump_to_file(&mut self, svc: &mut Services, ctx: &egui::Context, index: usize) {
        self.save_progress(svc, true);

        let spec = {
            let Some(phase) = &self.phase else {
                return;
            };

            let (card, source, backdrop_path, current) = match phase {
                PlayerPhase::Playing(state) => {
                    if state.is_youtube() {
                        return;
                    }

                    (state.card.clone(), state.source.clone(), state.backdrop_path.clone(), Some(state.file_index()))
                }
                PlayerPhase::Buffering(state) => (
                    state.card.clone(),
                    PlaySource::Torrent {
                        hash: state.hash.clone(),
                        files: state.files.clone(),
                        file_index: state.file_index,
                        start: state.resume_at,
                    },
                    state.backdrop_path.clone(),
                    None,
                ),
                PlayerPhase::Preparing(state) => {
                    let source = PlaySource::Plugin(state.play.clone());
                    (state.card.clone(), source, state.backdrop_path.clone(), Some(state.play.file_index))
                }
            };

            if current == Some(index) {
                return;
            }

            let (title, start) = {
                let Some(file) = source.files().get(index) else {
                    return;
                };

                (file.title.clone(), file.timecode)
            };

            let source = match source {
                PlaySource::Torrent { hash, files, .. } => {
                    PlaySource::Torrent { hash, files, file_index: index, start }
                }
                PlaySource::Plugin(play) => {
                    let Some(next) = play.at_file(index) else { return };

                    PlaySource::Plugin(Box::new(next))
                }
                PlaySource::Youtube { .. } => return,
            };

            LoadSpec { card, title, source, backdrop_path }
        };

        self.leave_plugin_file(svc);
        self.begin_load(svc, ctx, spec);
    }

    /// Seeks to `target`, or moves on to the next file when that is the end of this one.
    fn skip_or_next(&mut self, svc: &mut Services, ctx: &egui::Context, target: f64, view: &PlayingView) {
        let is_at_end = view.duration > 1.0 && target >= view.duration - 1.0;

        let is_next_on = svc.settings.player.auto_next && !self.sleep.holds_next();
        if is_at_end && view.has_next && is_next_on {
            self.next_file(svc, ctx);
            return;
        }

        self.seek_abs(svc, target);
    }

    fn toggle(&mut self, svc: &Services) {
        let Some(PlayerPhase::Playing(state)) = &mut self.phase else { return };

        let next = !state.is_paused;
        let is_applied = with_player(svc, |player| match player.set_paused(next) {
            Ok(()) => true,
            Err(error) => {
                warn!(%error, "pause failed");
                false
            }
        });

        if is_applied != Some(true) {
            return;
        }

        state.is_paused = next;
        if !next {
            self.sleep.on_resume();
        }
    }

    fn toggle_mute(&mut self, svc: &Services) {
        let Some(PlayerPhase::Playing(state)) = &mut self.phase else { return };

        let next = !state.is_muted;
        let is_applied = with_player(svc, |player| match player.set_muted(next) {
            Ok(()) => true,
            Err(error) => {
                warn!(%error, "mute failed");
                false
            }
        });

        if is_applied == Some(true) {
            state.is_muted = next;
        }
    }

    fn is_live(&self) -> bool {
        matches!(&self.phase, Some(PlayerPhase::Playing(state)) if state.is_live())
    }

    fn seek_rel(&mut self, svc: &Services, delta: f64, now: f64) {
        if self.is_live() {
            return;
        }

        seek_by(svc, delta);
        self.seek_mark = Some(SeekMark::after(self.seek_mark, delta, now));
        self.activity.poke(now);
    }

    fn seek_abs(&mut self, svc: &Services, to: f64) {
        if self.is_live() {
            return;
        }

        with_player(svc, |player| {
            log_player("seek_to", player.seek_to(to));
        });

        if let Some(PlayerPhase::Playing(state)) = &mut self.phase {
            state.time = to;
        }
    }
}

fn decoding(settings: &PlayerSettings) -> Decoding<'_> {
    match settings.decoding_mode() {
        DecodingMode::Off => Decoding::Software,
        DecodingMode::Auto => Decoding::Auto,
        DecodingMode::Custom => Decoding::Custom { hwdec: &settings.hwdec, codecs: &settings.hwdec_codecs },
    }
}

fn pauses(command: MediaCommand) -> bool {
    match command {
        MediaCommand::Play | MediaCommand::Pause | MediaCommand::Stop | MediaCommand::PlayPause => true,
        MediaCommand::SeekTo(_) | MediaCommand::SeekBy(_) | MediaCommand::Next | MediaCommand::Previous => false,
    }
}

/// Log a player control failure instead of dropping it silently.
fn log_player(op: &'static str, result: Result<(), cinebox_player::Error>) {
    if let Err(error) = result {
        warn!(%error, op, "player control failed");
    }
}

fn with_player<R>(svc: &Services, control: impl FnOnce(&dyn Player) -> R) -> Option<R> {
    let player = svc.player.as_deref()?;

    Some(control(player))
}

fn stop_player(svc: &Services) {
    with_player(svc, |player| player.stop());
}

fn seek_by(svc: &Services, delta: f64) {
    with_player(svc, |player| {
        log_player("seek_by", player.seek_by(delta));
    });
}

fn hide_resting_cursor(ctx: &egui::Context, video: Rect, alpha: f32) {
    let rests_on_video = ctx.pointer_hover_pos().is_some_and(|pos| video.contains(pos));

    if alpha <= 0.0 && rests_on_video && crate::platform::profile(ctx).is_desktop_window() {
        ctx.set_cursor_icon(CursorIcon::None);
    }
}

/// Every frame while the chrome fades, then often enough for its clock while it shows.
fn repaint_chrome(ctx: &egui::Context, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }

    if alpha < 1.0 {
        ctx.request_repaint();
        return;
    }

    ctx.request_repaint_after(CHROME_TICK);
}

fn player_tracks(svc: &Services) -> Vec<Track> {
    with_player(svc, |player| player.tracks()).unwrap_or_default()
}

fn failure_message(failure: &Failure) -> String {
    let message = match failure {
        Failure::Unsupported => t!("player.unsupported_format"),
        Failure::Network => t!("player.stream_failed"),
        Failure::Other(_) => t!("player.playback_failed"),
    };

    message.into_owned()
}

struct VideoFrame<'a> {
    scale: VideoScale,
    size: Option<[u32; 2]>,
    subtitle: Option<&'a str>,
    subtitle_scale: f64,
    /// Fills the rect wherever the picture does not.
    background: Color32,
    subtitle_fill: Color32,
    subtitle_outline: Color32,
}

/// Returns the cached render callback, rebuilding it only when the player
/// changes; allocating a new `Arc<CallbackFn>` per frame is waste.
fn video_callback(cache: &mut Option<VideoCallback>, player: Arc<dyn Player>) -> Arc<egui_glow::CallbackFn> {
    let cached = cache.as_ref().filter(|cached| Arc::ptr_eq(&cached.player, &player));

    if let Some(cached) = cached {
        return Arc::clone(&cached.callback);
    }

    let render_player = Arc::clone(&player);
    let callback = Arc::new(egui_glow::CallbackFn::new(move |info, painter| {
        let viewport = info.viewport_in_pixels();
        let fbo = painter.intermediate_fbo().map_or(0, |framebuffer| framebuffer.0.get());

        // Trace only: a failing frame fails again on every repaint, and the next one retries anyway.
        if let Err(error) = render_player.render(fbo, viewport.width_px, viewport.height_px) {
            trace!(%error, "video frame failed to render");
        }
    }));

    *cache = Some(VideoCallback { player, callback: Arc::clone(&callback) });

    callback
}

/// The app is drawn in the OS's floating video window (picture in picture),
/// whose buttons the OS draws.
fn is_os_floating(ctx: &egui::Context) -> bool {
    crate::platform::device(ctx).picture_in_picture().is_shown()
}

fn paint_video(
    ui: &Ui,
    rect: Rect,
    player: Option<Arc<dyn Player>>,
    cache: &mut Option<VideoCallback>,
    frame: &VideoFrame<'_>,
) {
    let Some(player) = player else {
        ui.painter().rect_filled(rect, 0.0, frame.background);
        return;
    };

    let draws_subtitles = player.features().draws_subtitles;
    match player.output() {
        VideoOutput::Rendered => {
            ui.painter().rect_filled(rect, 0.0, frame.background);
            let callback = video_callback(cache, player);
            ui.painter().add(egui::PaintCallback { rect, callback });
        }
        VideoOutput::Underlay => paint_underlay(ui, rect, player.as_ref(), frame),
    }

    if draws_subtitles {
        return;
    }

    if let Some(text) = frame.subtitle {
        paint_subtitle(ui, rect, text, frame);
    }
}

/// The picture shows through the window where nothing is painted, so only the
/// bars around it are filled. Until its size is known the whole rect stays dark.
fn paint_underlay(ui: &Ui, rect: Rect, player: &dyn Player, frame: &VideoFrame<'_>) {
    let pixels_per_point = ui.ctx().pixels_per_point();
    let area = to_area(rect);

    let Some(size) = frame.size else {
        ui.painter().rect_filled(rect, 0.0, frame.background);
        player.place_video(area.to_pixels(pixels_per_point));
        return;
    };

    let picture = fit_video(area, size, frame.scale);
    for bar in bars_around(rect, to_rect(picture)) {
        ui.painter().rect_filled(bar, 0.0, frame.background);
    }

    player.place_video(picture.to_pixels(pixels_per_point));
}

fn to_area(rect: Rect) -> Area {
    Area { x: rect.left(), y: rect.top(), width: rect.width(), height: rect.height() }
}

fn to_rect(area: Area) -> Rect {
    Rect::from_min_size(pos2(area.x, area.y), egui::vec2(area.width, area.height))
}

/// The parts of `outer` that `inner` leaves uncovered, as up to four bars.
fn bars_around(outer: Rect, inner: Rect) -> Vec<Rect> {
    let inner = inner.intersect(outer);
    if !inner.is_positive() {
        return vec![outer];
    }

    let top = Rect::from_min_max(outer.min, pos2(outer.right(), inner.top()));
    let bottom = Rect::from_min_max(pos2(outer.left(), inner.bottom()), outer.max);
    let left = Rect::from_min_max(pos2(outer.left(), inner.top()), pos2(inner.left(), inner.bottom()));
    let right = Rect::from_min_max(pos2(inner.right(), inner.top()), pos2(outer.right(), inner.bottom()));

    [top, bottom, left, right].into_iter().filter(Rect::is_positive).collect()
}

/// Subtitle height as a share of the video rect, close to mpv's default.
const SUBTITLE_SHARE: f32 = 0.053;
/// Distance of the last line from the rect's bottom edge, as a share of its height.
const SUBTITLE_MARGIN_SHARE: f32 = 0.05;
/// Outline width in points, drawn as offset copies (egui text has no stroke).
const SUBTITLE_OUTLINE: f32 = 2.0;

fn paint_subtitle(ui: &Ui, rect: Rect, text: &str, frame: &VideoFrame<'_>) {
    let size = rect.height() * SUBTITLE_SHARE * theme::narrow(frame.subtitle_scale);
    let font = egui::FontId::proportional(size);
    let wrap = rect.width() * 0.9;

    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, frame.subtitle_fill, wrap);
    job.halign = Align::Center;
    let galley = ui.painter().layout_job(job);

    let inset = crate::platform::edge_inset(ui.ctx());
    let margin = (rect.height() * SUBTITLE_MARGIN_SHARE).max(f32::from(inset.bottom));
    let top = rect.bottom() - margin - galley.size().y;
    let anchor = pos2(rect.center().x, top);

    let painter = ui.painter();
    for dx in [-SUBTITLE_OUTLINE, 0.0, SUBTITLE_OUTLINE] {
        for dy in [-SUBTITLE_OUTLINE, 0.0, SUBTITLE_OUTLINE] {
            let offset = egui::vec2(dx, dy);
            painter.galley_with_override_text_color(anchor + offset, galley.clone(), frame.subtitle_outline);
        }
    }
    painter.galley(anchor, galley, frame.subtitle_fill);
}

fn stream_error(error: cinebox_torrserver::Error) -> String {
    let error = JobError::from(error);
    UserError::from(&error).summary()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use cinebox_core::{CatalogItem, MediaKind, Section, TmdbId};

    use super::*;
    use crate::title::plugin_card;

    /// `Bind::request` spawns onto `egui_async`'s own runtime, independent of
    /// the UI ever polling it again, so dropping the `Bind` alone does not
    /// stop the task. This is the mechanism behind the "leaves the player
    /// while buffering" question: `PlayerScreen::stop` used to just drop
    /// `self.phase`.
    #[test]
    fn dropping_bind_leaves_the_spawned_task_running() {
        let completed = Arc::new(AtomicBool::new(false));
        let flag = completed.clone();

        let mut job: Bind<(), String> = Bind::new(true);
        job.set_abort(true);
        job.request(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            flag.store(true, Ordering::SeqCst);
            Ok(())
        });

        drop(job);
        std::thread::sleep(Duration::from_millis(400));

        assert!(
            completed.load(Ordering::SeqCst),
            "task should have run to completion: dropping Bind does not cancel it"
        );
    }

    /// The fix: calling `abort()` before the `Bind` is dropped/replaced does
    /// physically cancel the task (requires `set_abort(true)`, set in `begin_load`).
    #[test]
    fn explicit_abort_before_drop_cancels_the_task() {
        let completed = Arc::new(AtomicBool::new(false));
        let flag = completed.clone();

        let mut job: Bind<(), String> = Bind::new(true);
        job.set_abort(true);
        job.request(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            flag.store(true, Ordering::SeqCst);
            Ok(())
        });

        job.abort();
        drop(job);
        std::thread::sleep(Duration::from_millis(400));

        assert!(!completed.load(Ordering::SeqCst), "task should have been cancelled by abort()");
    }

    fn file(id: i32) -> TorrentFileRow {
        let number = u32::try_from(id).unwrap();

        TorrentFileRow {
            id,
            path: format!("Season 1/E{id:02}.mkv"),
            length: 1000,
            timecode: 0.0,
            number,
            season: Some(1),
            episode: Some(number),
            title: format!("Episode {id}"),
            still_url: None,
            runtime_minutes: Some(40),
            air_date: None,
        }
    }

    fn title(kind: MediaKind, title: &str) -> CatalogItem {
        CatalogItem {
            id: TmdbId::new(1),
            kind,
            title: title.to_owned(),
            year: Some(2024),
            vote: Some(8.0),
            poster_path: None,
        }
    }

    pub(super) fn spec(file_index: usize, count: i32) -> LoadSpec {
        LoadSpec {
            card: WatchCard::Tmdb { item: title(MediaKind::Tv, "Show"), section: Section::Tv },
            title: String::from("Episode"),
            source: PlaySource::Torrent {
                hash: String::from("deadbeef"),
                files: (1..=count).map(file).collect(),
                file_index,
                start: 12.0,
            },
            backdrop_path: None,
        }
    }

    pub(super) fn youtube_spec() -> LoadSpec {
        LoadSpec {
            card: WatchCard::Tmdb { item: title(MediaKind::Movie, "Movie"), section: Section::Movies },
            title: String::from("Trailer"),
            source: PlaySource::Youtube {
                video_url: String::from("https://example.test/v"),
                audio_url: None,
                http_header_fields: Vec::new(),
            },
            backdrop_path: None,
        }
    }

    #[test]
    fn state_from_spec_resumes_at_timecode() {
        let state = PlayerState::from_spec(&spec(0, 3));

        assert!((state.time - 12.0).abs() < f64::EPSILON);
        assert!(state.has_next());

        let last = PlayerState::from_spec(&spec(2, 3));
        assert!(!last.has_next());
    }

    #[test]
    fn segments_are_skipped_by_the_episode_of_the_open_file() {
        let state = PlayerState::from_spec(&spec(1, 3));

        let target = state.skip_target();

        let (kind, tmdb_id) = (MediaKind::Tv, TmdbId::new(1));
        assert_eq!(target, Some(skip::SkipTarget { kind, tmdb_id, season: Some(1), episode: Some(2) }));
    }

    #[test]
    fn a_card_of_a_plugin_has_no_segments_to_skip() {
        let card = LoadSpec { card: WatchCard::Plugin(Box::new(plugin_card("ch-101"))), ..spec(1, 3) };
        let state = PlayerState::from_spec(&card);

        let target = state.skip_target();

        assert_eq!(target, None);
    }

    #[test]
    fn youtube_spec_skips_playlist_and_resume() {
        let state = PlayerState::from_spec(&youtube_spec());

        assert!(state.is_youtube());
        assert!(!state.has_next());
        assert!(state.files().is_empty());
        assert!(state.time.abs() < f64::EPSILON);
    }

    #[test]
    fn http_stream_started_ignores_zero_duration_if_clock_moved() {
        assert!(!http_stream_started(0.0, 0.0));
        assert!(http_stream_started(0.4, 0.0));
        assert!(http_stream_started(0.0, 90.0));
    }

    fn state_starting_at(at: f64) -> PlayerState {
        let mut spec = spec(0, 3);
        if let PlaySource::Torrent { start, .. } = &mut spec.source {
            *start = at;
        }

        PlayerState::from_spec(&spec)
    }

    #[test]
    fn a_file_opened_at_its_end_starts_over_once() {
        let mut state = state_starting_at(2690.0);

        assert!(state.track_tail(2690.0, 2700.0));
        assert!(!state.has_played_before_tail, "its end must not hand over to the next file");

        assert!(!state.track_tail(2700.0, 2700.0));
        assert!(!state.track_tail(0.0, 2700.0));
        assert!(state.has_played_before_tail);
    }

    #[test]
    fn a_resume_mid_file_plays_on() {
        let mut state = state_starting_at(1200.0);

        assert!(!state.track_tail(1200.0, 2700.0));
        assert!(state.has_played_before_tail);
    }

    #[test]
    fn a_short_file_from_its_start_plays_on() {
        let mut state = state_starting_at(0.0);

        assert!(!state.track_tail(0.0, 20.0));
        assert!(state.has_played_before_tail);
    }

    #[test]
    fn toggle_popup_flips_same_kind_and_swaps_other() {
        let mut screen = PlayerScreen::default();

        screen.toggle_popup(Popup::Playlist);
        assert!(screen.popup == Popup::Playlist);

        screen.toggle_popup(Popup::Playlist);
        assert!(screen.popup == Popup::None);

        screen.toggle_popup(Popup::Settings(settings_popup::Page::Root));
        screen.toggle_popup(Popup::Settings(settings_popup::Page::Speed));
        assert!(screen.popup == Popup::None, "same discriminant toggles off");

        screen.toggle_popup(Popup::Settings(settings_popup::Page::Root));
        screen.toggle_popup(Popup::Playlist);
        assert!(screen.popup == Popup::Playlist);
    }
}
