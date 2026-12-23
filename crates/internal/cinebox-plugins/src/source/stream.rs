//! How a file is played, and what its source hears about it.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use url::Url;

use super::{Field, Mistake, read_list, read_object, refuse_repeated};
use crate::runtime::CallError;

const MAX_SUBTITLES: usize = 100;
const MAX_QUALITIES: usize = 50;

/// Everything the player has to know about a file. Its links may expire soon.
#[derive(Clone, PartialEq, Eq)]
pub struct Stream {
    pub url: String,

    pub kind: StreamKind,

    /// `Name: value` lines.
    pub headers: Vec<String>,

    /// Sound that is not in the video. A live stream never has it.
    pub audio_url: Option<String>,

    pub subtitles: Vec<Subtitle>,

    pub qualities: Vec<Quality>,

    pub is_live: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum StreamKind {
    /// The plugin did not say.
    #[default]
    #[serde(skip)]
    Unknown,

    Hls,

    Dash,

    File,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Subtitle {
    pub url: String,
    pub lang: Option<String>,
    pub title: Option<String>,
    pub format: Option<String>,
}

/// The same video in another size.
#[derive(Clone, PartialEq, Eq)]
pub struct Quality {
    pub id: String,
    pub title: String,
    pub url: String,
    pub audio_url: Option<String>,
}

/// Why the app asks for a stream once more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum StreamReason {
    /// The last link did not play, or stopped to.
    Failed,
}

/// How far a file was watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub event: ProgressEvent,
    pub position: Duration,
    pub duration: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ProgressEvent {
    Start,
    Position,
    Stop,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct StreamAnswer {
    url: Field<String>,
    #[serde(rename = "type")]
    kind: Field<StreamKind>,
    headers: Field<BTreeMap<String, String>>,
    audio: Field<String>,
    subtitles: Option<Value>,
    qualities: Option<Value>,
    live: Field<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SubtitleAnswer {
    url: Field<String>,
    lang: Field<String>,
    title: Field<String>,
    format: Field<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct QualityAnswer {
    id: Field<String>,
    title: Field<String>,
    url: Field<String>,
    audio: Field<String>,
}

struct Addresses<F> {
    can_reach: F,
}

impl Stream {
    #[must_use]
    fn has_separate_audio(&self) -> bool {
        self.audio_url.is_some() || self.qualities.iter().any(|quality| quality.audio_url.is_some())
    }
}

impl fmt::Debug for Stream {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Links and headers may hold a token.
        let mut shown = formatter.debug_struct("Stream");
        shown.field("kind", &self.kind).field("is_live", &self.is_live).finish_non_exhaustive()
    }
}

impl fmt::Debug for Subtitle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The link may hold a token.
        formatter.debug_struct("Subtitle").field("lang", &self.lang).field("title", &self.title).finish_non_exhaustive()
    }
}

impl fmt::Debug for Quality {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The links may hold a token.
        formatter.debug_struct("Quality").field("id", &self.id).field("title", &self.title).finish_non_exhaustive()
    }
}

impl Progress {
    /// What `onProgress` gets besides the file.
    #[must_use]
    pub(crate) fn options(self) -> Map<String, Value> {
        let mut options = Map::new();
        options.insert("event".to_owned(), json!(self.event));
        options.insert("positionSeconds".to_owned(), self.position.as_secs_f64().into());
        options.insert("durationSeconds".to_owned(), self.duration.as_secs_f64().into());

        options
    }
}

impl<F: Fn(&Url) -> bool> Addresses<F> {
    fn required(&self, name: &'static str, url: Field<String>) -> Result<String, Mistake> {
        self.optional(name, url)?.ok_or(Mistake::Missing(name))
    }

    fn optional(&self, name: &'static str, url: Field<String>) -> Result<Option<String>, Mistake> {
        let Some(url) = url.optional(name)? else { return Ok(None) };

        let Ok(url) = Url::parse(&url) else { return Err(Mistake::NotAnAddress(name)) };

        if !matches!(url.scheme(), "http" | "https") {
            return Err(Mistake::NotAnAddress(name));
        }

        if !(self.can_reach)(&url) {
            return Err(Mistake::OutOfReach(name));
        }

        // Not the text of the plugin: a player may find another host in it than the one checked here.
        Ok(Some(url.into()))
    }
}

fn read_headers(headers: Field<BTreeMap<String, String>>) -> Result<Vec<String>, Mistake> {
    let headers = headers.optional("headers")?.unwrap_or_default();
    let mut lines = Vec::with_capacity(headers.len());

    for (name, value) in headers {
        // Both refuse line breaks, so a value cannot add headers of its own.
        let can_be_sent = HeaderName::try_from(&name).is_ok() && HeaderValue::from_bytes(value.as_bytes()).is_ok();
        if !can_be_sent {
            return Err(Mistake::BadHeader);
        }

        lines.push(format!("{name}: {value}"));
    }

    Ok(lines)
}

fn read_subtitle(answer: &Value, addresses: &Addresses<impl Fn(&Url) -> bool>) -> Result<Subtitle, Mistake> {
    let fields: SubtitleAnswer = read_object(answer)?;

    Ok(Subtitle {
        url: addresses.required("url", fields.url)?,
        lang: fields.lang.optional("lang")?,
        title: fields.title.optional("title")?,
        format: fields.format.optional("format")?,
    })
}

fn read_subtitles(
    answer: Option<Value>,
    addresses: &Addresses<impl Fn(&Url) -> bool>,
) -> Result<Vec<Subtitle>, Mistake> {
    let Some(answer) = answer else { return Ok(Vec::new()) };

    read_list(answer, MAX_SUBTITLES, |entry| read_subtitle(&entry, addresses))
}

fn read_quality(answer: &Value, addresses: &Addresses<impl Fn(&Url) -> bool>) -> Result<Quality, Mistake> {
    let fields: QualityAnswer = read_object(answer)?;

    Ok(Quality {
        id: fields.id.id()?,
        title: fields.title.required("title")?,
        url: addresses.required("url", fields.url)?,
        audio_url: addresses.optional("audio", fields.audio)?,
    })
}

fn read_qualities(
    answer: Option<Value>,
    addresses: &Addresses<impl Fn(&Url) -> bool>,
) -> Result<Vec<Quality>, Mistake> {
    let Some(answer) = answer else { return Ok(Vec::new()) };

    let qualities = read_list(answer, MAX_QUALITIES, |entry| read_quality(&entry, addresses))?;
    refuse_repeated(qualities.iter().map(|quality| quality.id.as_str()))?;

    Ok(qualities)
}

fn read_fields(answer: &Value, addresses: &Addresses<impl Fn(&Url) -> bool>) -> Result<Stream, Mistake> {
    let fields: StreamAnswer = read_object(answer)?;

    let stream = Stream {
        url: addresses.required("url", fields.url)?,
        kind: fields.kind.optional("type")?.unwrap_or_default(),
        headers: read_headers(fields.headers)?,
        audio_url: addresses.optional("audio", fields.audio)?,
        subtitles: read_subtitles(fields.subtitles, addresses).map_err(|mistake| mistake.in_field("subtitles"))?,
        qualities: read_qualities(fields.qualities, addresses).map_err(|mistake| mistake.in_field("qualities"))?,
        is_live: fields.live.optional("live")?.unwrap_or_default(),
    };
    if stream.is_live && stream.has_separate_audio() {
        return Err(Mistake::LiveWithAudio);
    }

    Ok(stream)
}

/// `can_reach` decides about every address of the answer.
pub(crate) fn read_stream(answer: &Value, can_reach: impl Fn(&Url) -> bool) -> Result<Stream, CallError> {
    read_fields(answer, &Addresses { can_reach }).map_err(|mistake| mistake.into_error("stream"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://cdn.example.com/film.m3u8";

    fn read(answer: &Value) -> Result<Stream, CallError> {
        read_stream(answer, |url| url.host_str() == Some("cdn.example.com"))
    }

    fn reason(answer: &Value) -> String {
        let Err(CallError::WrongAnswer { what: "stream", reason }) = read(answer) else {
            panic!("the stream must be refused")
        };

        reason
    }

    fn quality(index: usize) -> Value {
        json!({ "id": index.to_string(), "title": "HD", "url": URL })
    }

    #[test]
    fn a_link_is_enough() {
        let stream = read(&json!({ "url": URL })).unwrap();

        let expected = Stream {
            url: URL.to_owned(),
            kind: StreamKind::Unknown,
            headers: Vec::new(),
            audio_url: None,
            subtitles: Vec::new(),
            qualities: Vec::new(),
            is_live: false,
        };
        assert_eq!(stream, expected);
    }

    #[test]
    fn a_full_answer_is_read() {
        let answer = json!({
            "url": URL,
            "type": "dash",
            "headers": { "Referer": "https://example.com/" },
            "audio": "https://cdn.example.com/film.m4a",
            "subtitles": [{ "url": "https://cdn.example.com/ru.srt", "lang": "ru", "title": "RU", "format": "srt" }],
            "qualities": [{ "id": "720", "title": "720p", "url": URL, "audio": "https://cdn.example.com/720.m4a" }],
            "live": false,
            "fromNewerApi": 1,
        });

        let stream = read(&answer).unwrap();

        let subtitle = Subtitle {
            url: "https://cdn.example.com/ru.srt".to_owned(),
            lang: Some("ru".to_owned()),
            title: Some("RU".to_owned()),
            format: Some("srt".to_owned()),
        };
        let quality = Quality {
            id: "720".to_owned(),
            title: "720p".to_owned(),
            url: URL.to_owned(),
            audio_url: Some("https://cdn.example.com/720.m4a".to_owned()),
        };
        let expected = Stream {
            url: URL.to_owned(),
            kind: StreamKind::Dash,
            headers: vec!["Referer: https://example.com/".to_owned()],
            audio_url: Some("https://cdn.example.com/film.m4a".to_owned()),
            subtitles: vec![subtitle],
            qualities: vec![quality],
            is_live: false,
        };
        assert_eq!(stream, expected);
    }

    #[test]
    fn a_stream_without_a_link_is_refused() {
        let refused = reason(&json!({ "type": "hls" }));

        assert_eq!(refused, "`url` is missing");
    }

    #[test]
    fn an_unknown_type_is_refused() {
        let refused = reason(&json!({ "url": URL, "type": "torrent" }));

        assert_eq!(refused, "`type` has a wrong value");
    }

    #[test]
    fn a_link_to_a_file_on_the_device_is_refused() {
        let refused = reason(&json!({ "url": "file:///etc/passwd" }));

        assert_eq!(refused, "`url` is not an http or https address");
    }

    #[test]
    fn a_link_without_a_host_is_refused() {
        let refused = reason(&json!({ "url": "film.mp4" }));

        assert_eq!(refused, "`url` is not an http or https address");
    }

    #[test]
    fn the_checked_address_is_the_one_that_is_played() {
        let stream = read(&json!({ "url": "https:\\\\cdn.example.com\\film\n.mp4" })).unwrap();

        assert_eq!(stream.url, "https://cdn.example.com/film.mp4");
    }

    #[test]
    fn a_link_to_a_foreign_place_is_refused() {
        let refused = reason(&json!({ "url": "http://192.168.0.1/film.mp4" }));

        assert_eq!(refused, "`url` leads to an address the plugin may not use");
    }

    #[test]
    fn audio_from_a_foreign_place_is_refused() {
        let refused = reason(&json!({ "url": URL, "audio": "http://192.168.0.1/film.m4a" }));

        assert_eq!(refused, "`audio` leads to an address the plugin may not use");
    }

    #[test]
    fn subtitles_from_a_foreign_place_are_refused() {
        let refused = reason(&json!({ "url": URL, "subtitles": [{ "url": "http://192.168.0.1/ru.srt" }] }));

        assert_eq!(refused, "`subtitles`: entry 0: `url` leads to an address the plugin may not use");
    }

    #[test]
    fn a_quality_from_a_foreign_place_is_refused() {
        let foreign = json!({ "id": "sd", "title": "SD", "url": "http://192.168.0.1/film.mp4" });

        let refused = reason(&json!({ "url": URL, "qualities": [quality(0), foreign] }));

        assert_eq!(refused, "`qualities`: entry 1: `url` leads to an address the plugin may not use");
    }

    #[test]
    fn a_quality_used_twice_is_refused() {
        let refused = reason(&json!({ "url": URL, "qualities": [quality(0), quality(0)] }));

        assert_eq!(refused, "`qualities`: entry 1: another entry has the same `id`");
    }

    #[test]
    fn too_many_qualities_are_refused() {
        let qualities: Vec<Value> = (0..=MAX_QUALITIES).map(quality).collect();

        let refused = reason(&json!({ "url": URL, "qualities": qualities }));

        assert_eq!(refused, "`qualities`: it has more than 50 entries");
    }

    #[test]
    fn too_many_subtitles_are_refused() {
        let subtitles = vec![json!({ "url": URL }); MAX_SUBTITLES + 1];

        let refused = reason(&json!({ "url": URL, "subtitles": subtitles }));

        assert_eq!(refused, "`subtitles`: it has more than 100 entries");
    }

    #[test]
    fn a_line_break_in_the_value_of_a_header_is_refused() {
        let headers = json!({ "Referer": "token\r\nHost: example.com" });

        let refused = reason(&json!({ "url": URL, "headers": headers }));

        assert_eq!(refused, "`headers` has a name or a value that cannot be sent");
    }

    #[test]
    fn a_line_break_in_the_name_of_a_header_is_refused() {
        let headers = json!({ "Referer: token\r\nHost": "example.com" });

        let refused = reason(&json!({ "url": URL, "headers": headers }));

        assert_eq!(refused, "`headers` has a name or a value that cannot be sent");
    }

    #[test]
    fn a_live_stream_has_no_separate_audio() {
        let refused = reason(&json!({ "url": URL, "audio": URL, "live": true }));

        assert_eq!(refused, "`live` cannot go with a separate `audio`");
    }

    #[test]
    fn a_live_stream_has_no_quality_with_separate_audio() {
        let with_audio = json!({ "id": "sd", "title": "SD", "url": URL, "audio": URL });

        let refused = reason(&json!({ "url": URL, "qualities": [with_audio], "live": true }));

        assert_eq!(refused, "`live` cannot go with a separate `audio`");
    }

    #[test]
    fn logs_do_not_show_links_and_headers() {
        let answer = json!({ "url": URL, "type": "hls", "headers": { "Cookie": "token" }, "qualities": [quality(0)] });
        let stream = read(&answer).unwrap();

        let shown = format!("{stream:?}");

        assert_eq!(shown, "Stream { kind: Hls, is_live: false, .. }");
    }

    #[test]
    fn a_plugin_hears_of_progress_in_seconds() {
        let progress = Progress {
            event: ProgressEvent::Position,
            position: Duration::from_millis(1_500),
            duration: Duration::from_secs(60),
        };

        let heard = Value::Object(progress.options());

        assert_eq!(heard, json!({ "event": "position", "positionSeconds": 1.5, "durationSeconds": 60.0 }));
    }
}
