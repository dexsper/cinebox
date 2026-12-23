//! Checks this side against android/jni-contract.json. The Java side has the
//! same checks in its unit tests (`JniContractTest`).

use std::collections::BTreeMap;
use std::ffi::CStr;

use cinebox::platform::{Direction, MediaCommand, PictureInPicture, TextAction, TextPurpose, UiSound};
use cinebox_player::{Decoding, Media, SEEK_SECS, StreamKind, SubtitleFile, Track, TrackKind};
use jni::NativeMethod;
use jni::sys::{JNINativeMethod, jint};
use serde_json::{Value, json};

use super::codes::{
    FailureKind, media_command, picture_in_picture, playback_failure, text_action, text_purpose, ui_sound,
};
use super::formats::{parse_tracks, request_headers, split_decoder_format, stream};
use super::methods::{JavaMethod, activity, player_state, video_player};
use crate::natives;

const CONTRACT: &str = include_str!("../../../../../android/jni-contract.json");
const PACKAGE: &str = "io/github/dexsper/cinebox/";
const SEEK_SECONDS: f64 = 12.5;
const START_SECONDS: f64 = 42.0;
const VIDEO_URL: &str = "https://cdn.example.com/video";
const AUDIO_URL: &str = "https://cdn.example.com/audio";
const SUBTITLE_URL: &str = "https://cdn.example.com/subtitles";

fn contract() -> Value {
    serde_json::from_str(CONTRACT).expect("android/jni-contract.json is valid JSON")
}

fn string_map(entries: &Value) -> BTreeMap<String, String> {
    let entries = entries.as_object().expect("an object of strings");
    let pairs = entries.iter().map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()));

    pairs.collect()
}

/// The `NAME: code` entries of the Java enum `class`, named from the app's package.
fn codes(class: &str) -> BTreeMap<String, jint> {
    let contract = contract();
    let entries = contract["codes"][format!("{PACKAGE}{class}")].as_object().expect("the enum is in the contract");
    let pairs = entries.iter().map(|(name, code)| (name.clone(), jint::try_from(code.as_i64().unwrap()).unwrap()));

    pairs.collect()
}

fn java_signatures(methods: &[JavaMethod]) -> BTreeMap<String, String> {
    let read = |method: &JavaMethod| {
        let signature = method.signature.sig().to_str().into_owned();
        (method.name.to_str().into_owned(), signature)
    };

    methods.iter().map(read).collect()
}

#[expect(unsafe_code, reason = "reads the name and signature back out of each registration entry")]
fn native_signatures(methods: &[NativeMethod<'_>]) -> BTreeMap<String, String> {
    let read = |method: &NativeMethod<'_>| {
        // SAFETY: `NativeMethod` is a `repr(transparent)` wrapper of `JNINativeMethod`.
        let raw = unsafe { &*std::ptr::from_ref(method).cast::<JNINativeMethod>() };
        // SAFETY: `native_method!` fills the name and the signature with static, nul-terminated strings.
        let name = unsafe { CStr::from_ptr(raw.name) };
        // SAFETY: as above.
        let signature = unsafe { CStr::from_ptr(raw.signature) };

        (name.to_str().unwrap().to_owned(), signature.to_str().unwrap().to_owned())
    };

    methods.iter().map(read).collect()
}

fn track(entry: &Value) -> Track {
    Track {
        id: entry["id"].as_i64().unwrap(),
        kind: track_kind(entry["kind"].as_str().unwrap()),
        lang: optional_string(&entry["language"]),
        title: optional_string(&entry["label"]),
        selected: entry["selected"].as_bool().unwrap(),
    }
}

fn track_kind(kind: &str) -> TrackKind {
    match kind {
        "video" => TrackKind::Video,
        "audio" => TrackKind::Audio,
        "sub" => TrackKind::Subtitle,
        _ => panic!("no track kind {kind:?}"),
    }
}

fn optional_string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn subtitle_file(entry: &Value) -> SubtitleFile {
    SubtitleFile {
        url: entry["url"].as_str().unwrap().to_owned(),
        lang: optional_string(&entry["lang"]),
        title: optional_string(&entry["title"]),
        format: optional_string(&entry["format"]),
    }
}

fn plain_media(url: &str) -> Media<'_> {
    Media {
        url,
        headers: &[],
        audio_url: None,
        http_proxy: None,
        start_seconds: 0.0,
        loudnorm: false,
        decoding: Decoding::Auto,
        kind: StreamKind::Unknown,
        subtitles: &[],
    }
}

fn sent_stream(media: &Media<'_>) -> Value {
    let json = stream(media).unwrap();

    serde_json::from_str(&json).unwrap()
}

#[test]
fn should_register_every_native_of_the_contract() {
    let contract = contract();
    let natives = &contract["natives"];

    assert_eq!(natives::CLASS.to_str(), natives["class"].as_str().unwrap());
    assert_eq!(native_signatures(natives::METHODS), string_map(&natives["methods"]));
}

#[test]
fn should_call_only_the_java_methods_of_the_contract() {
    let contract = contract();
    let calls = &contract["calls"];
    let classes = [
        ("CineboxActivity", activity::ALL),
        ("player/VideoPlayer", video_player::ALL),
        ("player/PlayerState", player_state::ALL),
    ];

    assert_eq!(calls.as_object().unwrap().len(), classes.len(), "a class of the contract is not called");
    for (class, methods) in classes {
        let expected = string_map(&calls[format!("{PACKAGE}{class}")]);
        assert_eq!(java_signatures(methods), expected, "{class}");
    }
}

#[test]
fn should_send_text_purposes_by_their_java_codes() {
    let purposes = [
        (TextPurpose::Text, "TEXT"),
        (TextPurpose::Url, "URL"),
        (TextPurpose::Secret, "SECRET"),
        (TextPurpose::Verbatim, "VERBATIM"),
    ];
    let sent = purposes.map(|(purpose, name)| (name.to_owned(), text_purpose(purpose)));

    assert_eq!(BTreeMap::from(sent), codes("text/TextPurpose"));
}

#[test]
fn should_send_text_actions_by_their_java_codes() {
    let actions = [(TextAction::Done, "DONE"), (TextAction::Search, "SEARCH")];
    let sent = actions.map(|(action, name)| (name.to_owned(), text_action(action)));

    assert_eq!(BTreeMap::from(sent), codes("text/TextAction"));
}

#[test]
fn should_send_ui_sounds_by_their_java_codes() {
    let navigate = |direction| UiSound::Navigate { direction, repeat: false };
    let sounds = [
        (UiSound::Activate, "ACTIVATE"),
        (navigate(Direction::Up), "UP"),
        (navigate(Direction::Down), "DOWN"),
        (navigate(Direction::Left), "LEFT"),
        (navigate(Direction::Right), "RIGHT"),
    ];
    let sent = sounds.map(|(sound, name)| (name.to_owned(), ui_sound(sound).0));

    assert_eq!(BTreeMap::from(sent), codes("system/UiSound"));
}

#[test]
fn should_read_every_java_media_command() {
    let expected = BTreeMap::from([
        ("PLAY".to_owned(), MediaCommand::Play),
        ("PAUSE".to_owned(), MediaCommand::Pause),
        ("PLAY_PAUSE".to_owned(), MediaCommand::PlayPause),
        ("STOP".to_owned(), MediaCommand::Stop),
        ("SEEK_TO".to_owned(), MediaCommand::SeekTo(SEEK_SECONDS)),
        ("FAST_FORWARD".to_owned(), MediaCommand::SeekBy(SEEK_SECS)),
        ("REWIND".to_owned(), MediaCommand::SeekBy(-SEEK_SECS)),
        ("NEXT".to_owned(), MediaCommand::Next),
        ("PREVIOUS".to_owned(), MediaCommand::Previous),
    ]);
    let codes = codes("media/MediaCommand");
    let read = codes.into_iter().map(|(name, code)| (name, media_command(code, SEEK_SECONDS).unwrap()));

    assert_eq!(read.collect::<BTreeMap<_, _>>(), expected);
}

#[test]
fn should_read_every_java_pip_state() {
    let expected = BTreeMap::from([
        ("OFF".to_owned(), PictureInPicture::Off),
        ("READY".to_owned(), PictureInPicture::Ready),
        ("SHOWN".to_owned(), PictureInPicture::Shown),
    ]);
    let codes = codes("player/PipState");
    let read = codes.into_iter().map(|(name, code)| (name, picture_in_picture(code)));

    assert_eq!(read.collect::<BTreeMap<_, _>>(), expected);
}

#[test]
fn should_read_every_java_playback_failure() {
    let expected = BTreeMap::from([
        ("NONE".to_owned(), None),
        ("UNSUPPORTED".to_owned(), Some(FailureKind::Unsupported)),
        ("NETWORK".to_owned(), Some(FailureKind::Network)),
        ("OTHER".to_owned(), Some(FailureKind::Other)),
    ]);
    let codes = codes("player/PlaybackFailure");
    let read = codes.into_iter().map(|(name, code)| (name, playback_failure(code)));

    assert_eq!(read.collect::<BTreeMap<_, _>>(), expected);
}

#[test]
fn should_ignore_codes_java_does_not_send() {
    assert_eq!(media_command(-1, 0.0), None);
    assert_eq!(picture_in_picture(-1), PictureInPicture::Off);
    assert_eq!(playback_failure(-1), Some(FailureKind::Other));
}

#[test]
fn should_parse_the_tracks_java_describes() {
    let contract = contract();
    let format = &contract["formats"]["tracks"];
    let entries = format["tracks"].as_array().unwrap();
    let expected: Vec<Track> = entries.iter().map(track).collect();

    assert_eq!(parse_tracks(format["text"].as_str().unwrap()), expected);
}

#[test]
fn should_skip_track_lines_it_cannot_read() {
    let tracks = parse_tracks("image\t1\t0\t\t\naudio\tfirst\t0\t\t\naudio\t2\n");

    assert_eq!(tracks, Vec::new());
}

#[test]
fn should_send_headers_as_java_reads_them() {
    let contract = contract();
    let format = &contract["formats"]["headers"];
    let lines: Vec<String> = serde_json::from_value(format["lines"].clone()).unwrap();

    assert_eq!(request_headers(&lines), format["text"].as_str().unwrap());
}

#[test]
fn should_send_a_stream_as_java_reads_it() {
    let contract = contract();
    let format = &contract["formats"]["stream"];
    let parsed = &format["parsed"];
    let headers = [parsed["headers"].as_str().unwrap().to_owned()];
    let subtitles = [subtitle_file(&parsed["subtitles"][0])];
    let media = Media {
        headers: &headers,
        start_seconds: START_SECONDS,
        kind: StreamKind::Hls,
        subtitles: &subtitles,
        ..plain_media(parsed["url"].as_str().unwrap())
    };
    let expected: Value = serde_json::from_str(format["text"].as_str().unwrap()).unwrap();

    let sent = sent_stream(&media);

    assert_eq!(sent, expected);
}

#[test]
fn should_send_a_separate_audio_stream() {
    let media = Media { audio_url: Some(AUDIO_URL), ..plain_media(VIDEO_URL) };

    let sent = sent_stream(&media);

    assert_eq!(sent["audioUrl"], AUDIO_URL);
}

#[test]
fn should_leave_out_what_a_subtitle_does_not_have() {
    let subtitles = [SubtitleFile { url: SUBTITLE_URL.to_owned(), lang: None, title: None, format: None }];
    let media = Media { subtitles: &subtitles, ..plain_media(VIDEO_URL) };

    let sent = sent_stream(&media);

    assert_eq!(sent["subtitles"], json!([{ "url": SUBTITLE_URL }]));
}

#[test]
fn should_split_the_decoder_format_java_describes() {
    let contract = contract();
    let format = &contract["formats"]["decoderFormat"];
    let expected = (format["codec"].as_str().unwrap(), format["color"].as_str().unwrap());

    assert_eq!(split_decoder_format(format["text"].as_str().unwrap()), expected);
}

#[test]
fn should_keep_the_colour_after_the_codec() {
    assert_eq!(split_decoder_format("avc1.64001F\tBT.709 limited"), ("avc1.64001F", "BT.709 limited"));
}
