//! What the OS does for the app, through `CineboxActivity`'s Java methods.
//! Every call runs on the thread driving the app (`android_main`).

use std::sync::{Arc, Mutex};

use cinebox::platform::{
    Device, DeviceEvent, EdgePixels, FieldText, FileRequest, MediaSessionState, Orientation, PictureInPicture, Profile,
    SpeechRequest, TextInputSpec, UiSound,
};
use eframe::egui;
use jni::Env;
use jni::objects::{JByteArray, JObject, JValue, JValueOwned};
use jni::sys::jint;

use crate::contract::codes;
use crate::contract::methods::{JavaMethod, activity};
use crate::events;
use crate::jvm::Java;

type Args<'local> = jni::errors::Result<Vec<JValueOwned<'local>>>;

pub struct AndroidDevice {
    java: Option<Java>,
    speech: bool,
    /// TVs come without a document picker, or with one the remote cannot use.
    has_file_picker: bool,
    /// Last metadata sent; Java decodes the artwork again on every send.
    shown: Mutex<Option<Metadata>>,
}

#[derive(PartialEq)]
struct Metadata {
    title: String,
    subtitle: Option<String>,
    duration_ms: i64,
    artwork: Option<Arc<[u8]>>,
}

impl Metadata {
    fn of(state: &MediaSessionState) -> Self {
        Self {
            title: state.title.clone(),
            subtitle: state.subtitle.clone(),
            duration_ms: millis(state.duration),
            artwork: state.artwork.clone(),
        }
    }
}

impl AndroidDevice {
    pub fn new(java: Option<Java>, profile: Profile) -> Self {
        let speech = java.as_ref().is_some_and(speech_available);
        let has_file_picker = java.is_some() && profile.is_handheld();

        Self { java, speech, has_file_picker, shown: Mutex::new(None) }
    }

    /// Calls a `void` method of the activity with what `args` builds; a failure is logged.
    fn call<F>(&self, method: &JavaMethod, args: F)
    where
        F: for<'local> FnOnce(&mut Env<'local>) -> Args<'local>,
    {
        let Some(java) = &self.java else {
            return;
        };

        let name = method.name.to_str();
        let _ = java.with_activity(&name, |env, activity| {
            let values = args(env)?;
            let borrowed: Vec<JValue<'_>> = values.iter().map(JValueOwned::borrow).collect();
            method.call(env, activity, &borrowed)?.v()
        });
    }

    fn show_metadata(&self, state: &MediaSessionState) {
        let metadata = Metadata::of(state);
        let Ok(mut shown) = self.shown.lock() else {
            return;
        };

        if shown.as_ref() == Some(&metadata) {
            return;
        }

        self.call(&activity::SET_MEDIA_METADATA, |env| {
            let title = env.new_string(&metadata.title)?;
            let subtitle = optional_string(env, metadata.subtitle.as_deref())?;
            let artwork = optional_bytes(env, metadata.artwork.as_deref())?;
            let duration = JValueOwned::Long(metadata.duration_ms);

            Ok(vec![
                JValueOwned::Object(title.into()),
                JValueOwned::Object(subtitle),
                duration,
                JValueOwned::Object(artwork),
            ])
        });

        *shown = Some(metadata);
    }

    fn clear_media_session(&self) {
        if let Ok(mut shown) = self.shown.lock() {
            *shown = None;
        }

        self.call(&activity::CLEAR_MEDIA_SESSION, |_| Ok(Vec::new()));
    }
}

impl Device for AndroidDevice {
    fn attach(&self, ctx: &egui::Context) {
        events::attach(ctx);
    }

    /// Through Java, not `AndroidApp::set_window_flags`: that takes a write
    /// lock `AndroidApp::poll_events` holds for reading while winit runs a
    /// frame, so calling it from the app deadlocks the UI thread.
    fn keep_screen_on(&self, on: bool) {
        self.call(&activity::KEEP_SCREEN_ON, |_| Ok(vec![JValueOwned::Bool(on)]));
    }

    fn set_orientation(&self, orientation: Orientation) {
        let is_landscape = orientation == Orientation::Landscape;
        self.call(&activity::LOCK_LANDSCAPE, |_| Ok(vec![JValueOwned::Bool(is_landscape)]));
    }

    fn covered_edges(&self) -> EdgePixels {
        events::covered()
    }

    fn keyboard_height(&self) -> u16 {
        events::keyboard()
    }

    fn play_sound(&self, sound: UiSound) {
        let (code, repeat) = codes::ui_sound(sound);
        self.call(&activity::PLAY_UI_SOUND, |_| Ok(vec![JValueOwned::Int(code), JValueOwned::Bool(repeat)]));
    }

    fn update_media_session(&self, state: Option<&MediaSessionState>) {
        let Some(state) = state else {
            self.clear_media_session();
            return;
        };

        self.show_metadata(state);
        self.call(&activity::SET_MEDIA_PLAYBACK, |_| {
            Ok(vec![
                JValueOwned::Bool(state.playing),
                JValueOwned::Long(millis(state.position)),
                JValueOwned::Bool(state.can_next),
                JValueOwned::Bool(state.can_previous),
            ])
        });
    }

    fn picture_in_picture(&self) -> PictureInPicture {
        events::picture_in_picture()
    }

    fn speech_input_available(&self) -> bool {
        self.speech
    }

    fn start_speech_input(&self, request: &SpeechRequest) {
        self.call(&activity::START_SPEECH_INPUT, |env| {
            let language = env.new_string(&request.language)?;
            Ok(vec![JValueOwned::Object(language.into())])
        });
    }

    fn stop_speech_input(&self) {
        self.call(&activity::STOP_SPEECH_INPUT, |_| Ok(Vec::new()));
    }

    fn soft_keyboard(&self) -> bool {
        true
    }

    fn start_text_input(&self, spec: TextInputSpec, field: &FieldText) {
        let purpose = codes::text_purpose(spec.purpose);
        let action = codes::text_action(spec.action);
        let (start, end) = selection(field);
        self.call(&activity::START_TEXT_INPUT, |env| {
            let text = env.new_string(&field.text)?;
            Ok(vec![
                JValueOwned::Int(purpose),
                JValueOwned::Int(action),
                JValueOwned::Object(text.into()),
                JValueOwned::Int(start),
                JValueOwned::Int(end),
            ])
        });
    }

    fn update_text_input(&self, field: &FieldText) {
        let (start, end) = selection(field);
        self.call(&activity::UPDATE_TEXT_INPUT, |env| {
            let text = env.new_string(&field.text)?;
            Ok(vec![JValueOwned::Object(text.into()), JValueOwned::Int(start), JValueOwned::Int(end)])
        });
    }

    fn stop_text_input(&self) {
        self.call(&activity::STOP_TEXT_INPUT, |_| Ok(Vec::new()));
    }

    fn can_pick_file(&self) -> bool {
        self.has_file_picker
    }

    fn pick_file(&self, request: &FileRequest) {
        let max_bytes = jint::try_from(request.max_bytes).unwrap_or(jint::MAX);
        self.call(&activity::PICK_FILE, |_| Ok(vec![JValueOwned::Int(max_bytes)]));
    }

    fn poll_event(&self) -> Option<DeviceEvent> {
        events::pop()
    }
}

/// In characters, which Java counts as code points.
fn selection(field: &FieldText) -> (jint, jint) {
    let start = jint::try_from(field.selection.start).unwrap_or(jint::MAX);
    let end = jint::try_from(field.selection.end).unwrap_or(jint::MAX);

    (start, end)
}

/// The TV layout when Java cannot be asked: the app was built for TVs first.
pub fn profile(java: Option<&Java>) -> Profile {
    let Some(java) = java else {
        return Profile::tv();
    };

    if ask(java, &activity::IS_TELEVISION).unwrap_or(true) {
        return Profile::tv();
    }

    Profile::handheld()
}

fn speech_available(java: &Java) -> bool {
    ask(java, &activity::IS_SPEECH_INPUT_AVAILABLE).unwrap_or(false)
}

/// Calls a `boolean` method of the activity; `None` when the call fails.
fn ask(java: &Java, method: &JavaMethod) -> Option<bool> {
    let name = method.name.to_str();
    java.with_activity(&name, |env, activity| method.call(env, activity, &[])?.z())
}

fn millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

pub(crate) fn optional_string<'local>(
    env: &mut Env<'local>,
    text: Option<&str>,
) -> jni::errors::Result<JObject<'local>> {
    let Some(text) = text else {
        return Ok(JObject::null());
    };

    Ok(env.new_string(text)?.into())
}

fn optional_bytes<'local>(env: &mut Env<'local>, bytes: Option<&[u8]>) -> jni::errors::Result<JObject<'local>> {
    let Some(bytes) = bytes else {
        return Ok(JObject::null());
    };

    let array: JByteArray<'local> = env.byte_array_from_slice(bytes)?;
    Ok(array.into())
}
