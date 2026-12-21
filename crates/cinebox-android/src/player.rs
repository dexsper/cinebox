//! The app's video player on Android: Media3 ExoPlayer in `VideoPlayer.java`,
//! showing the picture in a SurfaceView below the window.

use std::sync::{Mutex, PoisonError};

use cinebox_core::VideoScale;
use cinebox_player::{Error, Failure, Features, Media, PixelRect, Player, Snapshot, Track, VideoDecoder, VideoOutput};
use jni::objects::{JObject, JString, JValue};
use jni::refs::Global;
use jni::{Env, JavaVM};

use crate::contract::codes::{self, FailureKind};
use crate::contract::formats;
use crate::contract::methods::{JavaMethod, activity, player_state, video_player};
use crate::device::optional_string;
use crate::events;
use crate::jvm::Java;

pub struct ExoPlayer {
    vm: JavaVM,
    player: Global<JObject<'static>>,
    /// The app places the picture every frame; Java hears only of changes.
    placed: Mutex<Option<PixelRect>>,
}

impl ExoPlayer {
    pub fn attach(java: &Java) -> Option<Self> {
        let player = java.with_activity("videoPlayer", |env, activity| {
            let player = activity::VIDEO_PLAYER.call(env, activity, &[])?.l()?;
            env.new_global_ref(&player)
        })?;

        if player.as_obj().as_raw().is_null() {
            tracing::error!("the activity has no video player");
            return None;
        }

        Some(Self { vm: java.vm().clone(), player, placed: Mutex::new(None) })
    }

    fn call<T, F>(&self, what: &str, call: F) -> Result<T, Error>
    where
        F: FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>,
    {
        self.vm
            .attach_current_thread(|env| call(env, self.player.as_obj()))
            .map_err(|error| Error::platform(format!("{what}: {error}")))
    }

    /// Calls a `void` method of the player; a failure is returned.
    fn command(&self, method: &JavaMethod, args: &[JValue<'_>]) -> Result<(), Error> {
        let name = method.name.to_str();
        self.call(&name, |env, player| method.call(env, player, args)?.v())
    }
}

impl Player for ExoPlayer {
    fn output(&self) -> VideoOutput {
        VideoOutput::Underlay
    }

    /// AC3 and E-AC3 go out undecoded where the TV or receiver takes them, so
    /// level, speed and filters are theirs. Subtitles come as text for the app.
    fn features(&self) -> Features {
        Features {
            volume: false,
            speed: false,
            subtitle_delay: false,
            draws_subtitles: false,
            loudnorm: false,
            decoder_choice: false,
        }
    }

    fn on_change(&self, wake: Box<dyn Fn() + Send + Sync>) {
        events::set_player_wake(wake);
    }

    /// Java's networking follows the OS proxy by itself, so `http_proxy` is
    /// not passed on.
    fn load(&self, media: &Media<'_>) -> Result<(), Error> {
        let headers = formats::request_headers(media.headers);
        let start_ms = to_millis(media.start_seconds.max(0.0));

        self.call("load", |env, player| {
            let url = env.new_string(media.url)?;
            let headers = env.new_string(&headers)?;
            let audio = optional_string(env, media.audio_url)?;
            let args = [JValue::Object(&url), JValue::Object(&headers), JValue::Object(&audio), JValue::Long(start_ms)];

            video_player::LOAD.call(env, player, &args)?.v()
        })
    }

    fn stop(&self) {
        if let Err(error) = self.command(&video_player::STOP, &[]) {
            tracing::warn!(%error, "player stop failed");
        }
    }

    fn set_paused(&self, paused: bool) -> Result<(), Error> {
        self.command(&video_player::SET_PAUSED, &[JValue::Bool(paused)])
    }

    fn seek_by(&self, seconds: f64) -> Result<(), Error> {
        self.command(&video_player::SEEK_BY, &[JValue::Long(to_millis(seconds))])
    }

    fn seek_to(&self, seconds: f64) -> Result<(), Error> {
        self.command(&video_player::SEEK_TO, &[JValue::Long(to_millis(seconds))])
    }

    /// The app fits the picture itself and hands it to `place_video`.
    fn set_scale(&self, _scale: VideoScale) -> Result<(), Error> {
        Ok(())
    }

    /// Not offered: see `features`.
    fn set_speed(&self, _speed: f64) -> Result<(), Error> {
        Ok(())
    }

    /// Not offered: see `features`.
    fn set_volume(&self, _volume: f64) -> Result<(), Error> {
        Ok(())
    }

    /// Not offered: see `features`.
    fn set_muted(&self, _muted: bool) -> Result<(), Error> {
        Ok(())
    }

    fn select_audio(&self, id: i64) -> Result<(), Error> {
        let id = i32::try_from(id).map_err(Error::platform)?;
        self.command(&video_player::SELECT_AUDIO, &[JValue::Int(id)])
    }

    fn select_subtitle(&self, id: Option<i64>) -> Result<(), Error> {
        // `VideoPlayer.selectSubtitle` takes 0 for off.
        let id = i32::try_from(id.unwrap_or(0)).map_err(Error::platform)?;
        self.command(&video_player::SELECT_SUBTITLE, &[JValue::Int(id)])
    }

    /// The app draws the subtitles, at its own scale.
    fn set_subtitle_scale(&self, _scale: f64) -> Result<(), Error> {
        Ok(())
    }

    /// Not offered: see `features`.
    fn set_subtitle_delay(&self, _seconds: f64) -> Result<(), Error> {
        Ok(())
    }

    fn tracks(&self) -> Vec<Track> {
        let read = self.call("tracks", |env, player| text(env, player, &video_player::TRACKS));

        match read {
            Ok(lines) => formats::parse_tracks(&lines.unwrap_or_default()),
            Err(error) => {
                tracing::warn!(%error, "reading tracks failed");
                Vec::new()
            }
        }
    }

    /// One `PlayerState` of Java's, so every field comes from the same moment.
    fn snapshot(&self) -> Snapshot {
        let read = self.call("snapshot", |env, player| {
            let state = video_player::STATE.call(env, player, &[])?.l()?;
            snapshot(env, &state)
        });

        read.unwrap_or_else(|error| {
            tracing::warn!(%error, "reading player state failed");
            Snapshot::default()
        })
    }

    fn video_decoder(&self) -> Option<VideoDecoder> {
        let read = self.call("video_decoder", |env, player| {
            let name = text(env, player, &video_player::DECODER_NAME)?;
            let format = text(env, player, &video_player::DECODER_FORMAT)?;
            Ok((name, format))
        });

        let (name, format) = read.ok()?;
        let format = format.unwrap_or_default();
        let (codec, color) = formats::split_decoder_format(&format);

        Some(VideoDecoder { hwdec: name?, codec: codec.to_owned(), pixel_format: color.to_owned() })
    }

    fn place_video(&self, rect: PixelRect) {
        let mut placed = self.placed.lock().unwrap_or_else(PoisonError::into_inner);
        if *placed == Some(rect) {
            return;
        }

        let args = [JValue::Int(rect.x), JValue::Int(rect.y), JValue::Int(rect.width), JValue::Int(rect.height)];
        match self.command(&video_player::PLACE, &args) {
            Ok(()) => *placed = Some(rect),
            Err(error) => tracing::warn!(%error, "placing the video failed"),
        }
    }
}

fn snapshot(env: &mut Env, state: &JObject) -> jni::errors::Result<Snapshot> {
    let width = player_state::VIDEO_WIDTH.call(env, state, &[])?.i()?;
    let height = player_state::VIDEO_HEIGHT.call(env, state, &[])?.i()?;
    let position_ms = player_state::POSITION_MS.call(env, state, &[])?.j()?;
    let duration_ms = player_state::DURATION_MS.call(env, state, &[])?.j()?;

    Ok(Snapshot {
        paused: player_state::IS_PAUSED.call(env, state, &[])?.z()?,
        time: to_seconds(position_ms),
        duration: to_seconds(duration_ms),
        eof: player_state::HAS_ENDED.call(env, state, &[])?.z()?,
        volume: 100.0,
        muted: false,
        video_size: video_size(width, height),
        subtitle: text(env, state, &player_state::SUBTITLE)?,
        failure: failure(env, state)?,
    })
}

fn text(env: &mut Env, object: &JObject, method: &JavaMethod) -> jni::errors::Result<Option<String>> {
    let value = method.call(env, object, &[])?.l()?;

    let value = env.cast_local::<JString>(value)?;
    if value.as_raw().is_null() {
        return Ok(None);
    }

    value.try_to_string(env).map(Some)
}

fn failure(env: &mut Env, state: &JObject) -> jni::errors::Result<Option<Failure>> {
    let code = player_state::FAILURE.call(env, state, &[])?.i()?;
    let Some(kind) = codes::playback_failure(code) else {
        return Ok(None);
    };

    let failure = match kind {
        FailureKind::Unsupported => Failure::Unsupported,
        FailureKind::Network => Failure::Network,
        FailureKind::Other => {
            let message = text(env, state, &player_state::FAILURE_MESSAGE)?;
            Failure::Other(message.unwrap_or_default())
        }
    };

    Ok(Some(failure))
}

fn video_size(width: i32, height: i32) -> Option<[u32; 2]> {
    let width = u32::try_from(width).ok().filter(|&width| width > 0)?;
    let height = u32::try_from(height).ok().filter(|&height| height > 0)?;

    Some([width, height])
}

fn to_millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

fn to_seconds(millis: i64) -> f64 {
    millis as f64 / 1000.0
}
