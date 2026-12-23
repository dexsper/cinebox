//! Values that cross the boundary as text.

use cinebox_player::{Media, StreamKind, SubtitleFile, Track, TrackKind};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StreamRequest<'media> {
    url: &'media str,
    headers: String,
    // Left out, not null: Java's `optString` reads a null as the text "null".
    #[serde(skip_serializing_if = "Option::is_none")]
    audio_url: Option<&'media str>,
    start_ms: i64,
    #[serde(with = "KindName")]
    kind: StreamKind,
    subtitles: Vec<SubtitleRequest<'media>>,
}

#[derive(Serialize)]
struct SubtitleRequest<'media> {
    url: &'media str,
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<&'media str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<&'media str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<&'media str>,
}

#[derive(Serialize)]
#[serde(remote = "StreamKind", rename_all = "lowercase")]
enum KindName {
    Unknown,
    Hls,
    Dash,
    File,
}

impl<'media> From<&'media SubtitleFile> for SubtitleRequest<'media> {
    fn from(file: &'media SubtitleFile) -> Self {
        Self {
            url: &file.url,
            lang: file.lang.as_deref(),
            title: file.title.as_deref(),
            format: file.format.as_deref(),
        }
    }
}

/// `VideoPlayer.tracks()`: one `kind`, `id`, `selected`, `language`, `label`
/// line per track, tab-separated. Lines this side cannot read are skipped.
pub(crate) fn parse_tracks(lines: &str) -> Vec<Track> {
    lines.lines().filter_map(parse_track).collect()
}

/// The headers of a [`stream`]: one `Name: value` line each.
pub(crate) fn request_headers(headers: &[String]) -> String {
    headers.join("\n")
}

#[expect(clippy::cast_possible_truncation, reason = "`as` saturates, and no media time comes near the end of `i64`")]
pub(crate) fn to_millis(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

/// The JSON object `VideoPlayer.load` takes.
pub(crate) fn stream(media: &Media<'_>) -> serde_json::Result<String> {
    let request = StreamRequest {
        url: media.url,
        headers: request_headers(media.headers),
        audio_url: media.audio_url,
        start_ms: to_millis(media.start_seconds.max(0.0)),
        kind: media.kind,
        subtitles: media.subtitles.iter().map(SubtitleRequest::from).collect(),
    };

    serde_json::to_string(&request)
}

/// `VideoPlayer.decoderFormat()`: the codec and the colour description, tab-separated.
pub(crate) fn split_decoder_format(format: &str) -> (&str, &str) {
    format.split_once('\t').unwrap_or((format, ""))
}

fn parse_track(line: &str) -> Option<Track> {
    let mut fields = line.split('\t');
    let kind = match fields.next()? {
        "video" => TrackKind::Video,
        "audio" => TrackKind::Audio,
        "sub" => TrackKind::Subtitle,
        _ => return None,
    };

    let id = fields.next()?.parse().ok()?;
    let selected = fields.next()? == "1";
    let lang = non_empty(fields.next());
    let title = non_empty(fields.next());

    Some(Track { id, kind, lang, title, selected })
}

fn non_empty(field: Option<&str>) -> Option<String> {
    field.filter(|value| !value.is_empty()).map(str::to_owned)
}
