//! The wait for a plugin's link to a file, in place of the video.

use std::sync::Arc;

use cinebox_plugins::{CallError, Stream, StreamReason};
use egui::{Align2, Rect, Ui, UiBuilder, Vec2, pos2};
use egui_async::Bind;
use rust_i18n::t;
use tracing::warn;

use super::buffering::{STATUS_RISE, TITLE_RISE, Wall};
use super::{LoadSpec, PlayerState};
use crate::i18n::errors::UserError;
use crate::screens::play::{PlaySource, PluginPlay, WatchCard};
use crate::screens::title_pane::Look;
use crate::services::Services;
use crate::services::jobs::{self, JobError, PlaceQuery, StreamCall};
use crate::title::TitleId;
use crate::widgets;
use crate::widgets::page_state::{ErrorChoice, error_page};

// The spinner takes the place of the percent bar and its number.
const SPINNER_ROOM: f32 = 80.0;

/// One wait for a link plus everything needed to start playback after it.
pub(super) struct Preparing {
    pub card: WatchCard,
    pub title: String,
    pub backdrop_path: Option<String>,
    pub play: Box<PluginPlay>,
    pub reason: Option<StreamReason>,
    pub status: PreparingStatus,

    /// Ends with the seconds to start at. `Some` only while they are still looked up.
    place: Option<Bind<f64, JobError>>,
}

pub(super) enum PreparingStatus {
    Waiting(Bind<Stream, JobError>),
    Failed(UserError),
}

/// What a wait in place of the video tells.
struct Wait<'a> {
    title: &'a str,
    status: &'a str,
    backdrop_path: Option<&'a str>,
}

fn link_error(error: &JobError) -> UserError {
    let user = UserError::from(error);

    if !matches!(error, JobError::PluginCall(CallError::TimedOut)) {
        return user;
    }

    UserError { title: t!("player.link_timed_out").into_owned(), ..user }
}

fn ask(svc: &Services, play: &PluginPlay, reason: Option<StreamReason>) -> PreparingStatus {
    let Some(registry) = svc.plugins.registry() else {
        return PreparingStatus::Failed(link_error(&CallError::Unavailable.into()));
    };

    let Some(file) = play.handle() else {
        return PreparingStatus::Failed(UserError::new(t!("common.failed")));
    };

    let call = StreamCall { registry: Arc::clone(registry), source: play.source.clone(), file: file.clone(), reason };
    let mut job = Bind::new(true);
    job.set_abort(true);
    job.request(jobs::open_stream(call));

    PreparingStatus::Waiting(job)
}

impl Preparing {
    /// Asks for the link at once. `None` unless `spec` plays a plugin's file.
    #[must_use]
    pub(super) fn new(svc: &Services, spec: LoadSpec, reason: Option<StreamReason>) -> Option<Self> {
        let PlaySource::Plugin(mut play) = spec.source else { return None };

        play.stream = None;
        let status = ask(svc, &play, reason);

        let LoadSpec { card, title, backdrop_path, .. } = spec;

        Some(Self { card, title, backdrop_path, play, reason, status, place: None })
    }

    /// Playback will start where the file was left, which nobody has read yet.
    pub(super) fn look_up_place(&mut self, svc: &Services) {
        let Some(registry) = svc.plugins.registry() else { return };

        let Some(file) = self.play.files.get(self.play.file_index) else { return };

        let query = PlaceQuery {
            registry: Arc::clone(registry),
            source: self.play.source.clone(),
            title: TitleId::from(self.card.id()),
            file: file.clone(),
            db: svc.db.clone(),
            history: svc.watch_saves.clone(),
        };
        let mut place = Bind::new(true);
        place.set_abort(true);
        place.request(jobs::find_place(query));

        self.place = Some(place);
    }

    pub(super) fn poll(&mut self) {
        self.poll_place();
        self.poll_link();
    }

    fn poll_place(&mut self) {
        let Some(answer) = self.place.as_mut().and_then(Bind::take) else { return };

        self.place = None;

        match answer {
            Ok(place) => self.play.start_at(place),
            Err(error) => warn!(plugin = %self.play.source.plugin, %error, "cannot read where the file was left"),
        }
    }

    fn poll_link(&mut self) {
        let PreparingStatus::Waiting(job) = &mut self.status else { return };

        let Some(answer) = job.take() else { return };

        match answer {
            Ok(stream) => self.play.stream = Some(stream),
            Err(error) => {
                warn!(plugin = %self.play.source.plugin, %error, "the plugin gave no link");
                self.status = PreparingStatus::Failed(link_error(&error));
            }
        }
    }

    /// The plugin gave a link, and it is known where to start.
    #[must_use]
    pub(super) fn is_ready(&self) -> bool {
        self.play.stream.is_some() && self.place.is_none()
    }

    /// Call it before dropping the wait, which alone does not stop the job.
    pub(super) fn abort(&mut self) {
        self.abort_link();

        if let Some(place) = &mut self.place {
            place.abort();
        }
    }

    fn abort_link(&mut self) {
        if let PreparingStatus::Waiting(job) = &mut self.status {
            job.abort();
        }
    }

    pub(super) fn retry(&mut self, svc: &Services) {
        self.abort_link();
        self.play.stream = None;
        self.status = ask(svc, &self.play, self.reason);
    }

    #[must_use]
    pub(super) fn into_spec(self) -> LoadSpec {
        LoadSpec {
            card: self.card,
            title: self.title,
            source: PlaySource::Plugin(self.play),
            backdrop_path: self.backdrop_path,
        }
    }
}

fn paint_wait(ui: &mut Ui, look: Look<'_>, wait: &Wait<'_>) {
    let theme = look.theme;
    let rect = ui.max_rect();
    let wall = Wall { rect, backdrop_path: wait.backdrop_path };
    wall.paint(ui, look);

    let center = rect.center();

    ui.painter().text(
        pos2(center.x, center.y - TITLE_RISE),
        Align2::CENTER_CENTER,
        wait.title,
        theme.title_font(theme.text_display),
        theme.title,
    );

    ui.painter().text(
        pos2(center.x, center.y - STATUS_RISE),
        Align2::CENTER_CENTER,
        wait.status,
        theme.ui_font(theme.text_body),
        theme.muted_bright,
    );

    let room = Rect::from_center_size(pos2(center.x, center.y + 24.0), Vec2::splat(SPINNER_ROOM));
    let mut slot = ui.new_child(UiBuilder::new().max_rect(room));
    widgets::page_spinner(&mut slot, theme);
}

/// Fills `ui`. Returns what the viewer picked after a failure.
pub(super) fn paint(ui: &mut Ui, look: Look<'_>, preparing: &Preparing) -> Option<ErrorChoice> {
    let backdrop_path = preparing.backdrop_path.as_deref();

    if let PreparingStatus::Failed(error) = &preparing.status {
        let rect = ui.max_rect();
        Wall { rect, backdrop_path }.paint(ui, look);
        let mut page = ui.new_child(UiBuilder::new().max_rect(rect));

        return error_page(&mut page, look.theme, error);
    }

    paint_wait(ui, look, &Wait { title: &preparing.title, status: &t!("player.preparing"), backdrop_path });

    None
}

/// Fills `ui` while the stream of a link loads.
pub(super) fn paint_opening(ui: &mut Ui, look: Look<'_>, state: &PlayerState) {
    let backdrop_path = state.backdrop_path.as_deref();

    paint_wait(ui, look, &Wait { title: &state.title, status: &t!("player.preloading"), backdrop_path });
}

#[cfg(test)]
pub(super) mod tests {
    use cinebox_core::{Store, StoreError};
    use cinebox_plugins::{PluginId, SourceId, StreamKind};

    use super::super::tests::spec;
    use super::*;
    use crate::services::db_block_on;

    /// The second of three numbered episodes, from a plugin that is not installed.
    pub(in crate::screens::player) fn plugin_spec() -> LoadSpec {
        let torrent = spec(1, 3);
        let play = PluginPlay {
            source: SourceId { plugin: PluginId::parse("test.films").unwrap(), source: String::from("main") },
            card: String::from("tv:1"),
            release: String::from("dub"),
            files: torrent.source.files().to_vec(),
            handles: Arc::default(),
            file_index: 1,
            start: 12.0,
            stream: None,
            quality: None,
        };

        LoadSpec { source: PlaySource::Plugin(Box::new(play)), ..torrent }
    }

    pub(in crate::screens::player) fn stream() -> Stream {
        Stream {
            url: String::from("https://video.test/film.m3u8"),
            kind: StreamKind::Hls,
            headers: Vec::new(),
            audio_url: None,
            subtitles: Vec::new(),
            qualities: Vec::new(),
            is_live: false,
        }
    }

    fn services() -> Result<Services, StoreError> {
        let db = db_block_on(Store::memory())?;

        Ok(Services::test_with_db(Arc::new(db)))
    }

    fn answered(answer: Result<Stream, JobError>) -> Result<Preparing, StoreError> {
        let svc = services()?;
        let mut preparing = Preparing::new(&svc, plugin_spec(), None).unwrap();
        let mut job = Bind::new(true);
        job.fill(answer);
        preparing.status = PreparingStatus::Waiting(job);

        Ok(preparing)
    }

    #[test]
    fn a_torrent_has_no_link_to_prepare() -> Result<(), StoreError> {
        let svc = services()?;

        let preparing = Preparing::new(&svc, spec(0, 1), None);

        assert!(preparing.is_none());

        Ok(())
    }

    #[test]
    fn a_plugin_that_is_gone_fails_the_wait() -> Result<(), StoreError> {
        let svc = services()?;

        let preparing = Preparing::new(&svc, plugin_spec(), None).unwrap();

        assert!(matches!(preparing.status, PreparingStatus::Failed(_)));

        Ok(())
    }

    #[test]
    fn a_link_ends_the_wait() -> Result<(), StoreError> {
        let mut preparing = answered(Ok(stream()))?;

        preparing.poll();

        assert!(preparing.is_ready());
        assert_eq!(preparing.play.stream, Some(stream()));

        Ok(())
    }

    #[test]
    fn a_failure_waits_for_the_viewer() -> Result<(), StoreError> {
        let mut preparing = answered(Err(CallError::Unavailable.into()))?;

        preparing.poll();

        assert!(!preparing.is_ready());
        assert!(matches!(preparing.status, PreparingStatus::Failed(_)));

        Ok(())
    }

    #[test]
    fn an_old_link_is_not_played_again() -> Result<(), StoreError> {
        let svc = services()?;
        let mut played = plugin_spec();
        played.source.plugin_mut().unwrap().stream = Some(stream());

        let preparing = Preparing::new(&svc, played, Some(StreamReason::Failed)).unwrap();

        assert_eq!(preparing.play.stream, None);

        Ok(())
    }

    #[test]
    fn a_late_plugin_has_its_own_text() {
        let _guard = crate::i18n::lock_locale();

        let error = link_error(&CallError::TimedOut.into());

        assert_eq!(error.title, t!("player.link_timed_out"));
    }
}
