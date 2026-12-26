//! What the player does only for a stream that a plugin gave.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cinebox_core::TorrentPlaybackPrefs;
use cinebox_player::{Failure, Snapshot, SubtitleFile};
use cinebox_plugins::{ProgressEvent, StreamReason, Subtitle};
use egui::{Context, Ui};
use egui_async::Bind;
use tracing::warn;

use super::preparing::{self, Preparing};
use super::settings_popup::QualityChoice;
use super::{
    LoadMedia, LoadSpec, PlayerPhase, PlayerScreen, PlayerState, Popup, failure_message, finished_tail,
    http_stream_started, overlay, stop_player, stream_proxy,
};
use crate::app::nav::NavAction;
use crate::i18n::errors::UserError;
use crate::screens::play::{PlaySource, PluginPlay};
use crate::screens::title_pane::Look;
use crate::services::Services;
use crate::services::jobs::{self, JobError};
use crate::theme::Theme;
use crate::widgets::page_state::{ErrorChoice, error_page};

// A link that has played this long was good: its failure earns another one.
const LINK_TRIAL: Duration = Duration::from_secs(30);
// The place comes back from a player rounded to milliseconds.
const PLACE_ERROR: f64 = 0.01;

/// What outlives the links of one file.
#[derive(Debug, Default)]
pub(super) struct PluginWatch {
    // The plugin heard of the start, so it is owed the stop.
    is_start_told: bool,

    // The link is already a second one, asked for after a failure.
    is_link_renewed: bool,

    // How the link that failed was left, for the next one to go on the same way.
    left: LeftLink,
}

#[derive(Debug, Clone, Copy, Default)]
struct LeftLink {
    has_played_before_tail: bool,
    is_paused: bool,
}

impl PlayerState {
    /// Whether the stream runs, as far as `snapshot` tells.
    #[must_use]
    pub(super) fn has_started(&self, snapshot: &Snapshot) -> bool {
        if !self.is_plugin() {
            return http_stream_started(snapshot.time, snapshot.duration);
        }

        // ExoPlayer gives the place it was opened at for its position before anything has loaded.
        let has_moved = snapshot.time > self.source.start_seconds() + PLACE_ERROR;

        has_moved || snapshot.duration > 0.0
    }

    /// The plugin's stream is loading, and there is no picture or sound of it yet.
    #[must_use]
    pub(super) fn is_opening(&self) -> bool {
        let has_moved = self.time > self.source.start_seconds() + PLACE_ERROR;

        self.is_plugin() && self.video_size.is_none() && !has_moved
    }

    /// A player reports a stream that broke off as one that ended. For a plugin's stream it is a failure.
    pub(super) fn fail_if_broken_off(&mut self, snapshot: &Snapshot) {
        if !self.is_plugin() || self.error.is_some() {
            return;
        }

        if !snapshot.eof {
            self.has_run |= self.has_started(snapshot);
            return;
        }

        let is_in_tail = !self.is_live() && snapshot.time >= finished_tail(snapshot.duration);
        // An end before the stream ran is still the end of the one before it.
        if !self.has_run || is_in_tail {
            return;
        }

        warn!("a plugin's stream broke off");
        self.error = Some(failure_message(&Failure::Network));
    }

    /// The position to show and to go on from.
    #[must_use]
    pub(super) fn clock(&self, snapshot: &Snapshot) -> f64 {
        // The player reports zero while a link loads and after it broke off, which would lose the place.
        let is_lost = snapshot.time <= 0.0 || snapshot.failure.is_some();
        if is_lost && self.source.plugin().is_some() {
            return self.time;
        }

        snapshot.time
    }
}

impl PlayerScreen {
    /// Asks the plugin for a link to the file of `spec`; [`Self::poll_preparing`] plays it.
    pub(super) fn prepare(&mut self, svc: &Services, spec: LoadSpec, reason: Option<StreamReason>) {
        stop_player(svc);
        self.phase = Preparing::new(svc, spec, reason).map(PlayerPhase::Preparing);
    }

    pub(super) fn poll_preparing(&mut self, svc: &mut Services) {
        let Some(PlayerPhase::Preparing(preparing)) = &mut self.phase else { return };

        preparing.poll();

        if !preparing.is_ready() {
            return;
        }

        self.poll_prefs();

        if self.release_prefs.is_some() {
            return;
        }

        let Some(PlayerPhase::Preparing(ready)) = self.phase.take() else { return };

        let left = self.plugin_watch.left;
        let mut state = PlayerState::from_spec(&ready.into_spec());
        // A new link goes on inside the tail too, where a file opened anew would start over.
        state.is_start_checked = left.has_played_before_tail;
        state.has_played_before_tail = left.has_played_before_tail;

        self.phase = Some(PlayerPhase::Playing(state));
        self.load_current(svc);

        // A load always plays.
        if left.is_paused {
            self.pause(svc);
        }
    }

    fn poll_prefs(&mut self) {
        let Some(answer) = self.release_prefs.as_mut().and_then(Bind::take) else { return };

        self.release_prefs = None;

        match answer {
            Ok(prefs) => self.prefs = prefs,
            Err(error) => warn!(%error, "failed to load the playback prefs of a plugin's release"),
        }
    }

    pub(super) fn preparing_ui(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme) -> Option<NavAction> {
        let is_floating = self.is_floating(ui.ctx());

        let Some(PlayerPhase::Preparing(preparing)) = &mut self.phase else { return None };

        let video = ui.available_rect_before_wrap();
        let choice = preparing::paint(ui, Look { svc, theme }, preparing);

        let is_back_clicked = !is_floating && overlay::header(ui.ctx(), theme, video, &preparing.title, 1.0);
        if is_back_clicked {
            return Some(NavAction::GoBack);
        }

        if choice == Some(ErrorChoice::Retry) {
            preparing.retry(svc);
            self.plugin_watch.left.is_paused = false;
        }

        choice.and_then(ErrorChoice::nav)
    }

    /// Whether a page of the plugin's stream takes the place of the video and its controls.
    #[must_use]
    pub(super) fn has_plugin_page(&self, ctx: &Context) -> bool {
        match &self.phase {
            Some(PlayerPhase::Preparing(_)) => true,
            // The floating window has no room for a page with a button.
            Some(PlayerPhase::Playing(state)) => state.is_plugin() && state.error.is_some() && !self.is_floating(ctx),
            Some(PlayerPhase::Buffering(_)) | None => false,
        }
    }

    /// Answers a failure with a new link, once until playback goes on. `false` when the failure is to be shown.
    pub(super) fn refresh_link(&mut self, svc: &Services) -> bool {
        if self.plugin_watch.is_link_renewed {
            return false;
        }

        let is_paused = matches!(&self.phase, Some(PlayerPhase::Playing(state)) if state.is_paused);
        let is_renewed = self.renew_link(svc);
        self.plugin_watch.left.is_paused = is_paused;

        is_renewed
    }

    /// Asks for a new link and plays on from the same place. `false` when no plugin's stream is open.
    pub(super) fn renew_link(&mut self, svc: &Services) -> bool {
        let Some(PlayerPhase::Playing(state)) = &self.phase else { return false };

        let Some(play) = state.source.plugin() else { return false };

        let renewed = PluginPlay { start: state.time, stream: None, ..play.clone() };
        let spec = LoadSpec {
            card: state.card.clone(),
            title: state.title.clone(),
            source: PlaySource::Plugin(Box::new(renewed)),
            backdrop_path: state.backdrop_path.clone(),
        };

        self.plugin_watch.left = LeftLink { has_played_before_tail: state.has_played_before_tail, is_paused: false };
        self.plugin_watch.is_link_renewed = true;
        self.popup = Popup::None;
        // Now, while there is a position to tell: no link may follow.
        self.leave_plugin_file(svc);
        self.prepare(svc, spec, Some(StreamReason::Failed));

        true
    }

    /// Called every frame that the stream runs.
    pub(super) fn follow_plugin(&mut self, svc: &Services) {
        let Some(PlayerPhase::Playing(state)) = &self.phase else { return };

        if state.source.plugin().is_none() || state.error.is_some() {
            return;
        }

        if state.loaded_at.elapsed() > LINK_TRIAL {
            self.plugin_watch.is_link_renewed = false;
        }

        if self.plugin_watch.is_start_told {
            return;
        }

        self.plugin_watch.is_start_told = true;
        self.tell_plugin(svc, ProgressEvent::Start);
    }

    /// The file is left: the plugin hears of the stop if it heard of the start.
    pub(super) fn leave_plugin_file(&mut self, svc: &Services) {
        if std::mem::take(&mut self.plugin_watch.is_start_told) {
            self.tell_plugin(svc, ProgressEvent::Stop);
        }
    }

    /// `None` when there is nothing to choose from.
    #[must_use]
    pub(super) fn quality_choice(&self) -> Option<QualityChoice<'_>> {
        let Some(PlayerPhase::Playing(state)) = &self.phase else { return None };

        let play = state.source.plugin()?;
        let stream = play.stream.as_ref()?;
        if stream.qualities.is_empty() {
            return None;
        }

        Some(QualityChoice { options: &stream.qualities, chosen: play.quality.as_deref() })
    }

    /// Goes on from the same place in another quality; `None` is the stream's own link.
    pub(super) fn choose_quality(&mut self, svc: &mut Services, quality: Option<String>) {
        let Some(PlayerPhase::Playing(state)) = &mut self.phase else { return };

        let Some(play) = state.source.plugin_mut() else { return };

        if play.quality == quality {
            return;
        }

        play.quality = quality;
        play.start = state.time;
        state.loaded_at = Instant::now();
        state.has_run = false;
        let was_paused = std::mem::take(&mut state.is_paused);

        self.load_current(svc);

        // A load always plays.
        if was_paused {
            self.pause(svc);
        }
    }
}

/// The failure of a stream in place of the video. Returns what the viewer picked.
pub(super) fn failure_page(ui: &mut Ui, theme: &Theme, error: &str) -> Option<ErrorChoice> {
    ui.painter().rect_filled(ui.max_rect(), 0.0, theme.video_bg);

    error_page(ui, theme, &UserError::new(error))
}

/// Starts to read what was chosen for the release of `play`. `None` when there are no plugins to know it.
#[must_use]
pub(super) fn look_up_prefs(svc: &Services, play: &PluginPlay) -> Option<Bind<TorrentPlaybackPrefs, JobError>> {
    let registry = Arc::clone(svc.plugins.registry()?);
    let mut lookup = Bind::new(true);
    lookup.request(jobs::find_prefs(registry, play.release_key()));

    Some(lookup)
}

// A server at home is reached past the proxy.
fn is_on_internet(url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(url) else { return false };

    url.host_str().is_some_and(cinebox_net::is_internet_host)
}

fn player_kind(kind: cinebox_plugins::StreamKind) -> cinebox_player::StreamKind {
    match kind {
        cinebox_plugins::StreamKind::Hls => cinebox_player::StreamKind::Hls,
        cinebox_plugins::StreamKind::Dash => cinebox_player::StreamKind::Dash,
        cinebox_plugins::StreamKind::File => cinebox_player::StreamKind::File,
        cinebox_plugins::StreamKind::Unknown | _ => cinebox_player::StreamKind::Unknown,
    }
}

fn subtitle_file(subtitle: &Subtitle) -> SubtitleFile {
    SubtitleFile {
        url: subtitle.url.clone(),
        lang: subtitle.lang.clone(),
        title: subtitle.title.clone(),
        format: subtitle.format.clone(),
    }
}

/// `None` until the plugin gave a link.
#[must_use]
pub(super) fn load_media(svc: &Services, play: &PluginPlay, start: f64) -> Option<LoadMedia> {
    let stream = play.stream.as_ref()?;
    let link = play.link()?;

    Some(LoadMedia {
        url: link.url.to_owned(),
        headers: stream.headers.clone(),
        audio: link.audio_url.map(str::to_owned),
        proxy: if is_on_internet(link.url) { stream_proxy(svc) } else { None },
        start: if stream.is_live { 0.0 } else { start },
        kind: player_kind(stream.kind),
        subtitles: stream.subtitles.iter().map(subtitle_file).collect(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cinebox_core::{Store, StoreError};
    use cinebox_player::MpvPlayer;
    use cinebox_plugins::{Quality, Stream};

    use super::super::preparing::tests::{plugin_spec, stream};
    use super::super::tests::spec;
    use super::*;
    use crate::platform::{self, Navigation};
    use crate::services::db_block_on;

    const PLACE: f64 = 42.0;
    const LENGTH: f64 = 2_400.0;
    /// Generated by mpv, so nothing is asked of the network.
    const CLIP: &str = "av://lavfi:testsrc=duration=1:size=64x48:rate=25";

    fn services() -> Result<Services, StoreError> {
        let db = db_block_on(Store::memory())?;

        Ok(Services::test_with_db(Arc::new(db)))
    }

    fn state_at_place(spec: &LoadSpec) -> PlayerState {
        let mut state = PlayerState::from_spec(spec);
        state.time = PLACE;

        state
    }

    fn playing(spec: &LoadSpec) -> PlayerScreen {
        PlayerScreen { phase: Some(PlayerPhase::Playing(state_at_place(spec))), ..PlayerScreen::default() }
    }

    fn linked_spec(stream: Stream) -> LoadSpec {
        let mut spec = plugin_spec();
        spec.source.plugin_mut().unwrap().stream = Some(stream);

        spec
    }

    fn stream_with_full_hd() -> Stream {
        let full_hd = Quality {
            id: String::from("1080"),
            title: String::from("1080p"),
            url: String::from("https://video.test/1080.m3u8"),
            audio_url: None,
        };

        Stream { qualities: vec![full_hd], ..stream() }
    }

    fn stream_of_clips() -> Stream {
        let mut clips = stream_with_full_hd();
        clips.url = String::from(CLIP);
        clips.qualities[0].url = String::from(CLIP);

        clips
    }

    fn services_with_player() -> Result<Services, Box<dyn std::error::Error>> {
        let mut svc = services()?;
        svc.player = Some(Arc::new(MpvPlayer::headless()?));

        Ok(svc)
    }

    fn paused_on_clips() -> PlayerScreen {
        let mut state = state_at_place(&linked_spec(stream_of_clips()));
        state.is_paused = true;

        PlayerScreen { phase: Some(PlayerPhase::Playing(state)), ..PlayerScreen::default() }
    }

    fn is_player_paused(svc: &Services) -> bool {
        let player = svc.player.as_ref().unwrap();

        player.snapshot().paused
    }

    /// The plugin answers with a link that plays.
    fn answer_with_clips(screen: &mut PlayerScreen) {
        let Some(PlayerPhase::Preparing(preparing)) = &mut screen.phase else {
            panic!("no link is waited for");
        };

        preparing.play.stream = Some(stream_of_clips());
    }

    /// The state of a stream that ran up to `time`.
    fn state_that_ran(spec: &LoadSpec, time: f64) -> PlayerState {
        let mut state = PlayerState::from_spec(spec);
        let running = Snapshot { time, duration: LENGTH, ..Snapshot::default() };
        state.fail_if_broken_off(&running);

        state
    }

    fn end_at(time: f64) -> Snapshot {
        Snapshot { time, duration: LENGTH, eof: true, ..Snapshot::default() }
    }

    fn on_remote() -> Context {
        let ctx = Context::default();
        platform::set_navigation(&ctx, Navigation::Directional);

        ctx
    }

    fn open_play(screen: &PlayerScreen) -> &PluginPlay {
        match screen.phase.as_ref().unwrap() {
            PlayerPhase::Playing(state) => state.source.plugin().unwrap(),
            PlayerPhase::Preparing(preparing) => &preparing.play,
            PlayerPhase::Buffering(_) => panic!("a plugin's file does not buffer"),
        }
    }

    #[test]
    fn a_plugin_stream_keeps_its_place_until_it_starts() {
        let state = state_at_place(&plugin_spec());

        let time = state.clock(&Snapshot::default());

        assert!((time - PLACE).abs() < f64::EPSILON);
    }

    #[test]
    fn a_plugin_stream_that_broke_off_keeps_its_place() {
        let state = state_at_place(&plugin_spec());
        let broken = Snapshot { time: 1.0, failure: Some(Failure::Network), ..Snapshot::default() };

        let time = state.clock(&broken);

        assert!((time - PLACE).abs() < f64::EPSILON);
    }

    #[test]
    fn a_running_plugin_stream_follows_the_player() {
        let state = state_at_place(&plugin_spec());
        let running = Snapshot { time: 50.0, ..Snapshot::default() };

        let time = state.clock(&running);

        assert!((time - running.time).abs() < f64::EPSILON);
    }

    #[test]
    fn a_torrent_always_follows_the_player() {
        let state = state_at_place(&spec(0, 1));

        let time = state.clock(&Snapshot::default());

        assert!(time.abs() < f64::EPSILON);
    }

    #[test]
    fn the_place_a_stream_was_opened_at_is_no_start() {
        let spec = plugin_spec();
        let state = PlayerState::from_spec(&spec);
        let opened = Snapshot { time: spec.source.start_seconds(), ..Snapshot::default() };

        let has_started = state.has_started(&opened);

        assert!(!has_started);
    }

    #[test]
    fn a_plugin_stream_has_started_once_its_clock_moves() {
        let spec = plugin_spec();
        let state = PlayerState::from_spec(&spec);
        let moved = Snapshot { time: spec.source.start_seconds() + 0.5, ..Snapshot::default() };

        let has_started = state.has_started(&moved);

        assert!(has_started);
    }

    #[test]
    fn a_plugin_stream_has_started_once_its_length_is_known() {
        let state = PlayerState::from_spec(&plugin_spec());
        let loaded = Snapshot { duration: LENGTH, ..Snapshot::default() };

        let has_started = state.has_started(&loaded);

        assert!(has_started);
    }

    #[test]
    fn a_torrent_has_started_at_the_place_it_was_opened_at() {
        let spec = spec(0, 1);
        let state = PlayerState::from_spec(&spec);
        let opened = Snapshot { time: spec.source.start_seconds(), ..Snapshot::default() };

        let has_started = state.has_started(&opened);

        assert!(has_started);
    }

    #[test]
    fn an_end_in_the_middle_of_a_plugin_stream_is_a_failure() {
        let mut state = state_that_ran(&plugin_spec(), PLACE);

        state.fail_if_broken_off(&end_at(PLACE));

        assert!(state.error.is_some());
    }

    #[test]
    fn a_plugin_stream_that_played_to_its_end_has_not_failed() {
        let mut state = state_that_ran(&plugin_spec(), PLACE);

        state.fail_if_broken_off(&end_at(LENGTH));

        assert_eq!(state.error, None);
    }

    #[test]
    fn any_end_of_a_live_stream_is_a_failure() {
        let live = linked_spec(Stream { is_live: true, ..stream() });
        let mut state = state_that_ran(&live, PLACE);

        state.fail_if_broken_off(&end_at(LENGTH));

        assert!(state.error.is_some());
    }

    #[test]
    fn the_end_of_the_link_before_does_not_fail_the_new_one() {
        let mut state = PlayerState::from_spec(&plugin_spec());

        state.fail_if_broken_off(&end_at(PLACE));

        assert_eq!(state.error, None);
    }

    #[test]
    fn a_torrent_that_broke_off_has_no_failure() {
        let mut state = state_that_ran(&spec(0, 1), PLACE);

        state.fail_if_broken_off(&end_at(PLACE));

        assert_eq!(state.error, None);
    }

    #[test]
    fn a_failure_asks_for_a_link_from_the_same_place() -> Result<(), StoreError> {
        let svc = services()?;
        let mut screen = playing(&linked_spec(stream()));

        let is_refreshed = screen.refresh_link(&svc);

        let play = open_play(&screen);
        assert!(is_refreshed);
        assert!(matches!(screen.phase, Some(PlayerPhase::Preparing(_))));
        assert_eq!(play.stream, None);
        assert!((play.start - PLACE).abs() < f64::EPSILON);

        Ok(())
    }

    #[test]
    fn a_renewed_link_that_fails_is_not_renewed_again() -> Result<(), StoreError> {
        let svc = services()?;
        let mut screen = playing(&linked_spec(stream()));
        screen.plugin_watch.is_link_renewed = true;

        let is_refreshed = screen.refresh_link(&svc);

        assert!(!is_refreshed);
        assert!(matches!(screen.phase, Some(PlayerPhase::Playing(_))));

        Ok(())
    }

    #[test]
    fn a_torrent_has_no_link_to_renew() -> Result<(), StoreError> {
        let svc = services()?;
        let mut screen = playing(&spec(0, 1));

        let is_refreshed = screen.refresh_link(&svc);

        assert!(!is_refreshed);
        assert!(matches!(screen.phase, Some(PlayerPhase::Playing(_))));

        Ok(())
    }

    #[test]
    fn a_link_renewed_by_itself_keeps_the_pause() -> Result<(), Box<dyn std::error::Error>> {
        let mut svc = services_with_player()?;
        let mut screen = paused_on_clips();
        screen.refresh_link(&svc);
        answer_with_clips(&mut screen);

        screen.poll_preparing(&mut svc);

        assert!(is_player_paused(&svc));

        Ok(())
    }

    #[test]
    fn a_link_the_viewer_asked_for_plays() -> Result<(), Box<dyn std::error::Error>> {
        let mut svc = services_with_player()?;
        let mut screen = paused_on_clips();
        screen.renew_link(&svc);
        answer_with_clips(&mut screen);

        screen.poll_preparing(&mut svc);

        assert!(!is_player_paused(&svc));

        Ok(())
    }

    #[test]
    fn back_leaves_the_failure_page_at_once() {
        let mut state = state_at_place(&linked_spec(stream()));
        state.error = Some(String::from("broken"));
        let phase = Some(PlayerPhase::Playing(state));
        let mut screen = PlayerScreen { phase, has_controls_focus: true, ..PlayerScreen::default() };

        let is_consumed = screen.consume_escape(&on_remote());

        assert!(!is_consumed);
    }

    #[test]
    fn back_leaves_the_wait_for_a_link_at_once() -> Result<(), StoreError> {
        let svc = services()?;
        let mut screen = PlayerScreen { has_controls_focus: true, ..PlayerScreen::default() };
        screen.prepare(&svc, plugin_spec(), None);

        let is_consumed = screen.consume_escape(&on_remote());

        assert!(!is_consumed);

        Ok(())
    }

    #[test]
    fn back_hides_the_controls_of_a_running_stream_first() {
        let mut screen = playing(&linked_spec(stream()));
        screen.has_controls_focus = true;

        let is_consumed = screen.consume_escape(&on_remote());

        assert!(is_consumed);
    }

    #[test]
    fn a_running_stream_tells_of_its_start() -> Result<(), StoreError> {
        let svc = services()?;
        let mut screen = playing(&linked_spec(stream()));

        screen.follow_plugin(&svc);

        assert!(screen.plugin_watch.is_start_told);

        Ok(())
    }

    #[test]
    fn a_file_left_is_told_of_again_when_it_starts_again() -> Result<(), StoreError> {
        let svc = services()?;
        let mut screen = playing(&linked_spec(stream()));
        screen.plugin_watch.is_start_told = true;

        screen.leave_plugin_file(&svc);

        assert!(!screen.plugin_watch.is_start_told);

        Ok(())
    }

    #[test]
    fn another_quality_goes_on_from_the_same_place() -> Result<(), StoreError> {
        let mut svc = services()?;
        let mut screen = playing(&linked_spec(stream_with_full_hd()));

        screen.choose_quality(&mut svc, Some(String::from("1080")));

        let play = open_play(&screen);
        assert_eq!(play.quality.as_deref(), Some("1080"));
        assert!((play.start - PLACE).abs() < f64::EPSILON);

        Ok(())
    }

    #[test]
    fn another_quality_keeps_the_pause() -> Result<(), Box<dyn std::error::Error>> {
        let mut svc = services_with_player()?;
        let mut screen = paused_on_clips();

        screen.choose_quality(&mut svc, Some(String::from("1080")));

        assert!(is_player_paused(&svc));

        Ok(())
    }

    #[test]
    fn the_quality_that_plays_is_not_loaded_again() -> Result<(), StoreError> {
        let mut svc = services()?;
        let spec = linked_spec(stream_with_full_hd());
        let mut screen = playing(&spec);

        screen.choose_quality(&mut svc, None);

        let play = open_play(&screen);
        let first_start = spec.source.start_seconds();
        assert!((play.start - first_start).abs() < f64::EPSILON);

        Ok(())
    }

    #[test]
    fn a_stream_without_qualities_offers_no_choice() {
        let screen = playing(&linked_spec(stream()));

        assert!(screen.quality_choice().is_none());
    }

    #[test]
    fn a_stream_loads_with_its_headers_from_the_place() -> Result<(), StoreError> {
        let svc = services()?;
        let headers = vec![String::from("Referer: https://video.test/")];
        let spec = linked_spec(Stream { headers: headers.clone(), ..stream() });

        let load = load_media(&svc, spec.source.plugin().unwrap(), PLACE).unwrap();

        assert_eq!(load.url, stream().url);
        assert_eq!(load.headers, headers);
        assert_eq!(load.kind, cinebox_player::StreamKind::Hls);
        assert!((load.start - PLACE).abs() < f64::EPSILON);

        Ok(())
    }

    #[test]
    fn a_live_stream_loads_from_now() -> Result<(), StoreError> {
        let svc = services()?;
        let spec = linked_spec(Stream { is_live: true, ..stream() });

        let load = load_media(&svc, spec.source.plugin().unwrap(), PLACE).unwrap();

        assert!(load.start.abs() < f64::EPSILON);

        Ok(())
    }

    #[test]
    fn a_public_address_is_on_the_internet() {
        assert!(is_on_internet("https://video.example.com:8443/film.m3u8"));
    }

    #[test]
    fn a_server_at_home_is_not_on_the_internet() {
        assert!(!is_on_internet("http://192.168.1.10:8096/film.mkv"));
    }

    #[test]
    fn a_link_waits_for_what_was_chosen_for_the_release() -> Result<(), Box<dyn std::error::Error>> {
        let mut svc = services_with_player()?;
        let mut screen = PlayerScreen::default();
        screen.prepare(&svc, plugin_spec(), None);
        answer_with_clips(&mut screen);
        let mut lookup = Bind::new(true);
        lookup.request(std::future::pending());
        screen.release_prefs = Some(lookup);

        screen.poll_preparing(&mut svc);
        let is_waiting = matches!(screen.phase, Some(PlayerPhase::Preparing(_)));
        let chosen = TorrentPlaybackPrefs { speed: 1.5, ..TorrentPlaybackPrefs::default() };
        screen.release_prefs.as_mut().unwrap().fill(Ok(chosen));
        screen.poll_preparing(&mut svc);

        assert!(is_waiting);
        assert!(matches!(screen.phase, Some(PlayerPhase::Playing(_))));
        assert_eq!(screen.prefs, chosen);

        Ok(())
    }
}
