//! The `static native` methods of `io.github.dexsper.cinebox.bridge.Natives`,
//! called on the Java UI thread, or on the one that reads a picked file.
//! [`register`] binds them as the library loads, so they are found by this
//! table, not by their symbol names.

#![expect(unsafe_code, reason = "registering native methods trusts that each function matches its signature")]
#![expect(
    clippy::unnecessary_wraps,
    clippy::needless_pass_by_value,
    reason = "native_method! fixes the parameters and the result of each function"
)]

use cinebox::platform::{DeviceEvent, EdgePixels, FieldText, FilePick, SpeechEvent, TextInputEvent};
use jni::objects::{JByteArray, JClass, JString};
use jni::strings::JNIStr;
use jni::sys::{jdouble, jint};
use jni::{Env, NativeMethod, jni_str, native_method};

use crate::contract::codes;
use crate::events;

/// `Natives` in JNI form.
pub(crate) const CLASS: &JNIStr = jni_str!("io/github/dexsper/cinebox/bridge/Natives");

/// Every native method of `Natives`; `native_method!` checks each function against its signature.
///
/// A panic aborts the process, except in the methods that read a Java string
/// or array, where it becomes a Java exception.
pub(crate) const METHODS: &[NativeMethod<'static>] = &[
    native_method! { static fn on_media_command(code: jint, seconds: jdouble), catch_unwind = false },
    native_method! { static fn on_speech_listening(), catch_unwind = false },
    native_method! { static fn on_speech_partial(text: JString) },
    native_method! { static fn on_speech_result(text: JString) },
    native_method! { static fn on_speech_ended(), catch_unwind = false },
    native_method! { static fn on_text_edited(text: JString, start: jint, end: jint) },
    native_method! { static fn on_editor_action(), catch_unwind = false },
    native_method! { static fn on_keyboard_hidden(), catch_unwind = false },
    native_method! { static fn on_back(), catch_unwind = false },
    native_method! { static fn on_player_changed(), catch_unwind = false },
    native_method! { static fn on_picture_in_picture_changed(state: jint), catch_unwind = false },
    native_method! {
        static fn on_insets_changed(left: jint, top: jint, right: jint, bottom: jint, keyboard: jint),
        catch_unwind = false,
    },
    native_method! { static fn on_file_picked(name: JString, contents: jbyte[]) },
    native_method! { static fn on_file_pick_cancelled(), catch_unwind = false },
    native_method! { static fn on_file_too_big(), catch_unwind = false },
    native_method! { static fn on_file_pick_failed(reason: JString) },
];

type Outcome = jni::errors::Result<()>;

/// On the thread that loads the library, inside `JNI_OnLoad`.
pub(crate) fn register(env: &mut Env<'_>) -> Outcome {
    let class = env.find_class(CLASS)?;

    // SAFETY: `native_method!` built every entry of `METHODS` from a function
    // whose parameters it checked against the entry's signature.
    unsafe { env.register_native_methods(&class, METHODS) }
}

fn on_media_command(_env: &mut Env<'_>, _class: JClass<'_>, code: jint, seconds: jdouble) -> Outcome {
    if let Some(command) = codes::media_command(code, seconds) {
        events::push(DeviceEvent::Media(command));
    }

    Ok(())
}

fn on_speech_listening(_env: &mut Env<'_>, _class: JClass<'_>) -> Outcome {
    events::push(DeviceEvent::Speech(SpeechEvent::Listening));
    Ok(())
}

fn on_speech_partial(env: &mut Env<'_>, _class: JClass<'_>, text: JString<'_>) -> Outcome {
    let text = text.try_to_string(env)?;
    events::push(DeviceEvent::Speech(SpeechEvent::Partial(text)));
    Ok(())
}

fn on_speech_result(env: &mut Env<'_>, _class: JClass<'_>, text: JString<'_>) -> Outcome {
    let text = text.try_to_string(env)?;
    events::push(DeviceEvent::Speech(SpeechEvent::Final(text)));
    Ok(())
}

fn on_speech_ended(_env: &mut Env<'_>, _class: JClass<'_>) -> Outcome {
    events::push(DeviceEvent::Speech(SpeechEvent::Ended));
    Ok(())
}

/// `start` and `end` are in code points, which are Rust's characters.
fn on_text_edited(env: &mut Env<'_>, _class: JClass<'_>, text: JString<'_>, start: jint, end: jint) -> Outcome {
    let text = text.try_to_string(env)?;
    let start = usize::try_from(start).unwrap_or(0);
    let end = usize::try_from(end).unwrap_or(0);
    let field = FieldText { text, selection: start..end };

    events::push(DeviceEvent::Text(TextInputEvent::Edited(field)));
    Ok(())
}

fn on_editor_action(_env: &mut Env<'_>, _class: JClass<'_>) -> Outcome {
    events::push(DeviceEvent::Text(TextInputEvent::Action));
    Ok(())
}

fn on_keyboard_hidden(_env: &mut Env<'_>, _class: JClass<'_>) -> Outcome {
    events::push(DeviceEvent::Text(TextInputEvent::KeyboardHidden));
    Ok(())
}

fn on_back(_env: &mut Env<'_>, _class: JClass<'_>) -> Outcome {
    events::push(DeviceEvent::Back);
    Ok(())
}

fn on_player_changed(_env: &mut Env<'_>, _class: JClass<'_>) -> Outcome {
    events::wake_player();
    Ok(())
}

fn on_picture_in_picture_changed(_env: &mut Env<'_>, _class: JClass<'_>, state: jint) -> Outcome {
    events::set_picture_in_picture(codes::picture_in_picture(state));
    Ok(())
}

/// In physical pixels.
#[expect(clippy::too_many_arguments, reason = "the parameters of Natives.onInsetsChanged")]
fn on_insets_changed(
    _env: &mut Env<'_>,
    _class: JClass<'_>,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
    keyboard: jint,
) -> Outcome {
    let pixels = |inset: jint| u16::try_from(inset).unwrap_or(0);
    let edges = EdgePixels { left: pixels(left), top: pixels(top), right: pixels(right), bottom: pixels(bottom) };

    events::set_covered(edges, pixels(keyboard));
    Ok(())
}

fn on_file_picked(env: &mut Env<'_>, _class: JClass<'_>, name: JString<'_>, contents: JByteArray<'_>) -> Outcome {
    let name = name.try_to_string(env)?;
    let contents = env.convert_byte_array(&contents)?;

    events::push(DeviceEvent::File(FilePick::Picked { name, contents }));
    Ok(())
}

fn on_file_pick_cancelled(_env: &mut Env<'_>, _class: JClass<'_>) -> Outcome {
    events::push(DeviceEvent::File(FilePick::Cancelled));
    Ok(())
}

fn on_file_too_big(_env: &mut Env<'_>, _class: JClass<'_>) -> Outcome {
    events::push(DeviceEvent::File(FilePick::TooBig));
    Ok(())
}

fn on_file_pick_failed(env: &mut Env<'_>, _class: JClass<'_>, reason: JString<'_>) -> Outcome {
    let reason = reason.try_to_string(env)?;
    events::push(DeviceEvent::File(FilePick::Failed(reason)));
    Ok(())
}
