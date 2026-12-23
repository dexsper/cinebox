//! libmpv through its OpenGL render API (`vo=libmpv`), drawn into the window's
//! GL context. The only `unsafe` in the crate: a `Send` impl (all access goes
//! through the mutex) and the self-referential render-context setup.

#![expect(unsafe_code, reason = "wraps libmpv's render context behind a safe player API")]

mod subtitles;

use std::ffi::{CStr, CString, c_void};
use std::fmt;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, MutexGuard};

use cinebox_core::VideoScale;
use libmpv2::events::Event;
use libmpv2::render::{OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType};
use libmpv2::{Mpv, MpvInitializer, mpv_error};
use tracing::{debug, info, warn};

use self::subtitles::{SubtitleFiles, UNTITLED};
use crate::error::Error;
use crate::player::{
    Chapter, Decoding, Failure, Features, Media, Player, Snapshot, Track, TrackKind, VideoDecoder, VideoOutput,
};

/// eframe glow `get_proc_address` loader.
pub type GlLoader = Arc<dyn Fn(&CStr) -> *const c_void + Send + Sync>;

/// The window's display connection, for hardware decoding without copies.
///
/// VAAPI needs it to share decoded frames with the GL context; without it mpv
/// falls back to a copying decoder. The pointer must stay valid while the
/// [`MpvPlayer`] lives.
#[derive(Debug, Clone, Copy)]
pub enum NativeDisplay {
    Wayland(NonNull<c_void>),
    X11(NonNull<c_void>),
    None,
}

/// mpv drawing into the window's GL context. Used only on the eframe/glow UI
/// thread (paint callback + controls).
pub struct MpvPlayer {
    engine: Mutex<Engine>,
}

/// `render` is dropped before `mpv` (declaration order). The `'static`
/// lifetime on `RenderContext` is a self-referential borrow of `mpv`; `mpv` is
/// boxed so its address is stable across moves.
struct Engine {
    render: Option<RenderContext<'static>>,
    mpv: Box<Mpv>,
    playback: Playback,
    subtitles: SubtitleFiles,
}

/// How the file given to the last `loadfile` fares, from mpv's events.
#[derive(Debug)]
enum Playback {
    /// mpv has not opened it yet: an error still in the queue is the previous file's.
    Requested,

    Started,

    Failed(Failure),
}

impl fmt::Debug for MpvPlayer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("MpvPlayer").finish_non_exhaustive()
    }
}

// SAFETY: `Engine` is driven exclusively on the eframe/glow UI thread, but the
// glow paint callback closure must be `Send + Sync`, so the `MpvPlayer` it
// captures has to cross that bound. `Mutex<Engine>: Sync` only needs
// `Engine: Send`; all access goes through the mutex, so its mpv handle is never
// used concurrently. A subtitle thread has a client handle of its own.
unsafe impl Send for Engine {}

impl Drop for Engine {
    fn drop(&mut self) {
        self.render.take();
        self.subtitles.finish(&self.mpv);
    }
}

impl Engine {
    fn new(render: Option<RenderContext<'static>>, mpv: Box<Mpv>) -> Self {
        Self { render, mpv, playback: Playback::Requested, subtitles: SubtitleFiles::default() }
    }

    fn load(&mut self, media: &Media<'_>) -> Result<(), Error> {
        self.poll_events();
        self.playback = Playback::Requested;
        self.subtitles.replace(media.subtitles);

        load_file(&self.mpv, media)
    }

    /// Empties mpv's event queue without waiting.
    fn poll_events(&mut self) {
        while let Some(event) = self.mpv.wait_event(0.0) {
            match event {
                Ok(Event::StartFile) => self.playback = Playback::Started,
                // Before `StartFile` the event is the previous file's.
                Ok(Event::FileLoaded) if matches!(self.playback, Playback::Started) => {
                    self.subtitles.add_to(&self.mpv);
                }
                Ok(_) => {}
                // Nothing here is asynchronous or observed, so only a file that ended on an error gives one.
                Err(error) if matches!(self.playback, Playback::Started) => {
                    self.playback = Playback::Failed(playback_failure(&error));
                }
                Err(error) => debug!(%error, "mpv event error outside playback"),
            }
        }

        self.subtitles.select_awaited(&self.mpv);
    }

    fn failure(&self) -> Option<Failure> {
        match &self.playback {
            Playback::Requested | Playback::Started => None,
            Playback::Failed(failure) => Some(failure.clone()),
        }
    }
}

impl MpvPlayer {
    /// Create libmpv with `vo=libmpv` and an OpenGL render context.
    ///
    /// The GL context must be current on this thread (eframe glow backend).
    ///
    /// # Errors
    ///
    /// Missing bundled libmpv, or render-context creation failure.
    pub fn attach(loader: GlLoader, display: NativeDisplay) -> Result<Self, Error> {
        let mpv = Box::new(Mpv::with_initializer(|init| init_options(&init, "libmpv")).map_err(|_| Error::MpvInit)?);
        // SAFETY: `mpv` is boxed, and `Engine` declares `render` before `mpv`, so the
        // context is dropped first.
        let render = unsafe { create_render(&mpv, loader, display)? };
        info!("mpv render context attached");

        let engine = Engine::new(Some(render), mpv);
        Ok(Self { engine: Mutex::new(engine) })
    }

    /// Without a window, with the app's options: no picture and no sound,
    /// and [`Player::render`] fails. For tests of playback itself.
    ///
    /// # Errors
    ///
    /// Missing bundled libmpv.
    pub fn headless() -> Result<Self, Error> {
        let options = |init: MpvInitializer| {
            init_options(&init, "null")?;
            init.set_option("ao", "null")
        };

        let mpv = Box::new(Mpv::with_initializer(options).map_err(|_| Error::MpvInit)?);
        Ok(Self { engine: Mutex::new(Engine::new(None, mpv)) })
    }

    fn engine(&self) -> MutexGuard<'_, Engine> {
        self.engine.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set<T: libmpv2::SetData>(&self, name: &str, value: T) -> Result<(), Error> {
        self.engine().mpv.set_property(name, value).map_err(|error| Error::mpv_prop(name, error))
    }

    fn command(&self, name: &str, args: &[&str]) -> Result<(), Error> {
        self.engine().mpv.command(name, args).map_err(Error::mpv)
    }
}

impl Player for MpvPlayer {
    fn output(&self) -> VideoOutput {
        VideoOutput::Rendered
    }

    fn features(&self) -> Features {
        Features::ALL
    }

    /// mpv calls back for every new frame, from its own thread.
    fn on_change(&self, wake: Box<dyn Fn() + Send + Sync>) {
        let mut engine = self.engine();
        if let Some(render) = engine.render.as_mut() {
            render.set_update_callback(wake);
        }
    }

    fn load(&self, media: &Media<'_>) -> Result<(), Error> {
        self.engine().load(media)
    }

    fn stop(&self) {
        self.engine().subtitles.replace(&[]);

        if let Err(error) = self.command("stop", &[]) {
            warn!(%error, "mpv stop failed");
        }
    }

    fn set_paused(&self, paused: bool) -> Result<(), Error> {
        self.set("pause", paused)
    }

    fn seek_by(&self, seconds: f64) -> Result<(), Error> {
        let amount = format!("{seconds}");
        self.command("seek", &[&amount, "relative"])
    }

    fn seek_to(&self, seconds: f64) -> Result<(), Error> {
        let amount = format!("{seconds}");
        self.command("seek", &[&amount, "absolute"])
    }

    fn set_scale(&self, scale: VideoScale) -> Result<(), Error> {
        let params = scale_params(scale);

        self.set("keepaspect", params.keep_aspect)?;
        self.set("video-unscaled", false)?;
        self.set("panscan", params.panscan)?;
        self.set("video-zoom", params.zoom)
    }

    fn set_speed(&self, speed: f64) -> Result<(), Error> {
        self.set("speed", speed)
    }

    fn set_volume(&self, volume: f64) -> Result<(), Error> {
        self.set("volume", volume)
    }

    fn set_muted(&self, muted: bool) -> Result<(), Error> {
        self.set("mute", muted)
    }

    fn select_audio(&self, id: i64) -> Result<(), Error> {
        self.set("aid", id)
    }

    fn select_subtitle(&self, id: Option<i64>) -> Result<(), Error> {
        self.engine().subtitles.pick(id);

        let Some(id) = id else {
            return self.set("sid", "no".to_owned());
        };

        self.set("sid", id)
    }

    fn set_subtitle_scale(&self, scale: f64) -> Result<(), Error> {
        self.set("sub-scale", scale)
    }

    fn set_subtitle_delay(&self, seconds: f64) -> Result<(), Error> {
        self.set("sub-delay", seconds)
    }

    /// Real track list from mpv's indexed `track-list/N/*` properties.
    fn tracks(&self) -> Vec<Track> {
        read_tracks(&self.engine().mpv)
    }

    /// From mpv's indexed `chapter-list/N/*` properties.
    fn chapters(&self) -> Vec<Chapter> {
        let engine = self.engine();

        let mpv = &engine.mpv;
        let count: i64 = mpv.get_property("chapter-list/count").unwrap_or(0);

        let mut chapters = Vec::new();
        for index in 0..count {
            let Ok(start) = mpv.get_property(&format!("chapter-list/{index}/time")) else {
                continue;
            };

            let title: Option<String> = mpv
                .get_property(&format!("chapter-list/{index}/title"))
                .ok()
                .filter(|title: &String| !title.is_empty());

            chapters.push(Chapter { start, title });
        }

        chapters
    }

    fn snapshot(&self) -> Snapshot {
        let mut engine = self.engine();
        engine.poll_events();

        let mpv = &engine.mpv;
        let width: i64 = mpv.get_property("dwidth").unwrap_or(0);
        let height: i64 = mpv.get_property("dheight").unwrap_or(0);

        Snapshot {
            paused: mpv.get_property("pause").unwrap_or(false),
            time: mpv.get_property("time-pos").unwrap_or(0.0),
            duration: mpv.get_property("duration").unwrap_or(0.0),
            eof: mpv.get_property("eof-reached").unwrap_or(false),
            volume: mpv.get_property("volume").unwrap_or(100.0),
            muted: mpv.get_property("mute").unwrap_or(false),
            video_size: display_size(width, height),
            subtitle: None,
            failure: engine.failure(),
        }
    }

    fn video_decoder(&self) -> Option<VideoDecoder> {
        let engine = self.engine();
        let text = |name: &str| engine.mpv.get_property::<String>(name).ok().filter(|value| !value.is_empty());

        Some(VideoDecoder {
            hwdec: text("hwdec-current")?,
            codec: text("video-format").unwrap_or_default(),
            // Hardware frames report the surface type in `pixelformat` and the real format here.
            pixel_format: text("video-params/hw-pixelformat")
                .or_else(|| text("video-params/pixelformat"))
                .unwrap_or_default(),
        })
    }

    fn render(&self, fbo: u32, width: i32, height: i32) -> Result<(), Error> {
        let engine = self.engine();
        let Some(render) = engine.render.as_ref() else {
            return Err(Error::MpvInit);
        };
        if width <= 0 || height <= 0 {
            return Ok(());
        }
        // mpv takes the GL framebuffer name as a C `int`: the same bits, not the same value.
        render.render::<()>(fbo.cast_signed(), width, height, true).map_err(Error::mpv)
    }
}

/// # Safety
///
/// The returned context borrows `mpv` for `'static`: `mpv` must not move and must outlive it.
unsafe fn create_render(mpv: &Mpv, loader: GlLoader, display: NativeDisplay) -> Result<RenderContext<'static>, Error> {
    let mut params = vec![
        RenderParam::ApiType(RenderParamApiType::OpenGl),
        RenderParam::InitParams(OpenGLInitParams { get_proc_address: load_gl, ctx: loader }),
    ];

    match display {
        NativeDisplay::Wayland(ptr) => params.push(RenderParam::WaylandDisplay(ptr.as_ptr())),
        NativeDisplay::X11(ptr) => params.push(RenderParam::X11Display(ptr.as_ptr())),
        NativeDisplay::None => {}
    }
    let render = mpv.create_render_context(params).map_err(Error::mpv)?;
    // SAFETY: `Engine` boxes `Mpv` so its address is stable. `render` is stored
    // in a field that is dropped before `mpv`.
    Ok(unsafe { std::mem::transmute::<RenderContext<'_>, RenderContext<'static>>(render) })
}

fn load_gl(loader: &GlLoader, name: &str) -> *mut c_void {
    let Ok(cname) = CString::new(name) else {
        return std::ptr::null_mut();
    };
    loader(cname.as_c_str()).cast_mut()
}

/// Stream kind from mpv `track-list/N/type`.
fn track_kind(raw: &str) -> Option<TrackKind> {
    match raw {
        "video" => Some(TrackKind::Video),
        "audio" => Some(TrackKind::Audio),
        "sub" => Some(TrackKind::Subtitle),
        _ => None,
    }
}

fn read_tracks(mpv: &Mpv) -> Vec<Track> {
    let count: i64 = mpv.get_property("track-list/count").unwrap_or(0);
    let mut tracks = Vec::new();

    for index in 0..count {
        let kind_raw: String = mpv.get_property(&format!("track-list/{index}/type")).unwrap_or_default();

        let Some(kind) = track_kind(&kind_raw) else {
            continue;
        };

        let Ok(id) = mpv.get_property(&format!("track-list/{index}/id")) else {
            continue;
        };

        let lang: Option<String> = mpv.get_property(&format!("track-list/{index}/lang")).ok();
        let title: Option<String> = mpv.get_property(&format!("track-list/{index}/title")).ok();
        let title = title.filter(|title| title != UNTITLED);
        let selected: bool = mpv.get_property(&format!("track-list/{index}/selected")).unwrap_or(false);

        tracks.push(Track { id, kind, lang, title, selected });
    }

    tracks
}

fn display_size(width: i64, height: i64) -> Option<[u32; 2]> {
    let width = u32::try_from(width).ok().filter(|w| *w > 0)?;
    let height = u32::try_from(height).ok().filter(|h| *h > 0)?;

    Some([width, height])
}

/// mpv's `start` option for a resume position; `none` plays from the beginning.
fn start_option(start_seconds: f64) -> String {
    let is_resume = start_seconds.is_finite() && start_seconds > 0.5;

    if is_resume { format!("{start_seconds}") } else { String::from("none") }
}

/// Replaces the file playing with `media`, playing.
fn load_file(mpv: &Mpv, media: &Media<'_>) -> Result<(), Error> {
    apply_play_opts(mpv, media)?;
    mpv.command("loadfile", &[media.url, "replace"]).map_err(Error::mpv)?;

    // After `loadfile`: mpv keeps the pause across it.
    mpv.set_property("pause", false).map_err(|error| Error::mpv_prop("pause", error))
}

/// The options every player starts with; `vo` is `libmpv` in the app.
fn init_options(init: &MpvInitializer, vo: &str) -> Result<(), libmpv2::Error> {
    init.set_option("vo", vo)?;
    init.set_option("video-timing-offset", 0i64)?;
    init.set_option("input-vo-keyboard", false)?;
    init.set_option("input-default-bindings", false)?;
    init.set_option("osd-level", 1i64)?;
    // Without it mpv unloads the file at its end and clears `eof-reached` at
    // once, so a poll once a frame never sees the end; with it the last frame
    // stays, and the end stays visible.
    init.set_option("keep-open", "yes")?;
    // Its own pause there would undo at once any unpause on the last frame,
    // the media keys' too (they set `pause` past the app), so a poll could
    // never see Play pressed after the sleep timer's pause.
    init.set_option("keep-open-pause", false)?;

    // stats.lua and console.lua observe `current-window-scale` and `focused`,
    // whose getters wait on the VO thread under the core lock. Under the render
    // API that thread waits for our render, so each resize froze the UI until
    // mpv's 200 ms timeout. Both are unreachable here: default bindings are off.
    for name in ["osc", "load-stats-overlay", "load-console"] {
        disable_optional(init, name)?;
    }

    // OS media session (SMTC on Windows): headset buttons and media
    // keys reach the player. libmpv leaves it off; older system
    // libmpv on Linux has no such option.
    match init.set_option("media-controls", true) {
        Ok(()) | Err(libmpv2::Error::Raw(mpv_error::OptionNotFound)) => {}
        Err(error) => return Err(error),
    }

    Ok(())
}

/// Turns off an option that an older system libmpv may not have.
fn disable_optional(init: &MpvInitializer, name: &str) -> Result<(), libmpv2::Error> {
    match init.set_option(name, false) {
        Ok(()) | Err(libmpv2::Error::Raw(mpv_error::OptionNotFound)) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Header fields, external audio, proxy, start and `af` are always written (an
/// empty string or `none` clears them) so one load cannot inherit another's.
fn apply_play_opts(mpv: &Mpv, media: &Media<'_>) -> Result<(), Error> {
    set_list(mpv, "http-header-fields", media.headers.iter().map(String::as_str))?;

    // A property, not a `loadfile` option: mpv 0.38 put a playlist index before the options
    // argument, and the 0.35 the Linux packages ship rejects that form with -4.
    set_prop(mpv, "start", start_option(media.start_seconds))?;

    set_list(mpv, "audio-files", media.audio_url)?;

    let proxy = media.http_proxy.unwrap_or("");
    set_prop(mpv, "http-proxy", proxy.to_owned())?;

    apply_decoding(mpv, media.decoding)?;

    if media.loudnorm {
        set_prop(mpv, "af", "loudnorm".to_owned())?;
        return Ok(());
    }

    set_prop(mpv, "af", String::new())?;
    Ok(())
}

/// `hwdec-codecs` goes back to mpv's default when not given, so a custom list does not outlive its load.
fn apply_decoding(mpv: &Mpv, decoding: Decoding<'_>) -> Result<(), Error> {
    let (hwdec, codecs) = match decoding {
        Decoding::Software => ("no", ""),
        Decoding::Auto => ("auto", ""),
        Decoding::Custom { hwdec, codecs } => (hwdec, codecs),
    };

    let hwdec = if hwdec.is_empty() { "auto" } else { hwdec };
    set_prop(mpv, "hwdec", hwdec.to_owned())?;

    if !codecs.is_empty() {
        return set_prop(mpv, "hwdec-codecs", codecs.to_owned());
    }

    match mpv.get_property::<String>("option-info/hwdec-codecs/default-value") {
        Ok(default) => set_prop(mpv, "hwdec-codecs", default),
        Err(error) => {
            warn!(%error, "mpv has no default hwdec-codecs");
            Ok(())
        }
    }
}

fn set_prop(mpv: &Mpv, name: &'static str, value: String) -> Result<(), Error> {
    if let Err(error) = mpv.set_property(name, value) {
        warn!(%error, prop = name, "mpv set_property failed");
        return Err(Error::mpv_prop(name, error));
    }

    Ok(())
}

/// Replaces a list option. Items go one by one because a joined list is split on characters they
/// contain: headers on a comma, `audio-files` on `:` (Unix) or `;` (Windows), as in `https://`.
fn set_list<'item>(mpv: &Mpv, name: &str, items: impl IntoIterator<Item = &'item str>) -> Result<(), Error> {
    let change = |operation: &str, value: &str| {
        mpv.command("change-list", &[name, operation, value]).map_err(|error| {
            warn!(%error, prop = name, operation, "mpv change-list failed");
            Error::mpv_prop(name, error)
        })
    };

    change("clr", "")?;

    for item in items {
        change("append", item)?;
    }

    Ok(())
}

/// Why mpv gave up on a file.
fn playback_failure(error: &libmpv2::Error) -> Failure {
    let libmpv2::Error::Raw(code) = error else { return Failure::Other(error.to_string()) };

    match *code {
        mpv_error::LoadingFailed => Failure::Network,
        mpv_error::UnknownFormat | mpv_error::NothingToPlay => Failure::Unsupported,
        _ => Failure::Other(error.to_string()),
    }
}

/// mpv property values for one [`VideoScale`] mode.
#[derive(Debug, Clone, Copy, PartialEq)]
struct ScaleParams {
    keep_aspect: bool,
    panscan: f64,
    zoom: f64,
}

fn scale_params(scale: VideoScale) -> ScaleParams {
    let keep_aspect = scale != VideoScale::Fill;
    let panscan = if scale == VideoScale::Expand { 1.0 } else { 0.0 };

    let zoom = match scale {
        VideoScale::Zoom115 => 1.15f64.log2(),
        VideoScale::Zoom130 => 1.30f64.log2(),
        VideoScale::Default | VideoScale::Expand | VideoScale::Fill => 0.0,
    };

    ScaleParams { keep_aspect, panscan, zoom }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_kind_parses_mpv_names() {
        assert_eq!(track_kind("video"), Some(TrackKind::Video));
        assert_eq!(track_kind("audio"), Some(TrackKind::Audio));
        assert_eq!(track_kind("sub"), Some(TrackKind::Subtitle));
        assert_eq!(track_kind("unknown"), None);
    }

    #[test]
    fn resume_position_becomes_start_seconds() {
        assert_eq!(start_option(42.5), "42.5");
        assert_eq!(start_option(0.51), "0.51");
        assert_eq!(start_option(5_400.0), "5400");
    }

    #[test]
    fn short_or_invalid_resume_starts_from_the_beginning() {
        assert_eq!(start_option(0.0), "none");
        assert_eq!(start_option(0.5), "none");
        assert_eq!(start_option(-3.0), "none");
        assert_eq!(start_option(f64::NAN), "none");
        assert_eq!(start_option(f64::INFINITY), "none");
    }

    #[test]
    fn display_size_needs_both_sides() {
        assert_eq!(display_size(1920, 803), Some([1920, 803]));
        assert_eq!(display_size(0, 803), None);
        assert_eq!(display_size(1920, -1), None);
    }

    #[test]
    fn scale_modes_map_to_mpv_properties() {
        let default = scale_params(VideoScale::Default);
        assert!(default.keep_aspect);
        assert!((default.panscan - 0.0).abs() < f64::EPSILON);
        assert!((default.zoom - 0.0).abs() < f64::EPSILON);

        let fill = scale_params(VideoScale::Fill);
        assert!(!fill.keep_aspect);

        let expand = scale_params(VideoScale::Expand);
        assert!(expand.keep_aspect);
        assert!((expand.panscan - 1.0).abs() < f64::EPSILON);

        let zoom = scale_params(VideoScale::Zoom115);
        assert!((zoom.zoom - 1.15f64.log2()).abs() < f64::EPSILON);
        assert!((scale_params(VideoScale::Zoom130).zoom - 1.30f64.log2()).abs() < f64::EPSILON);
    }
}
