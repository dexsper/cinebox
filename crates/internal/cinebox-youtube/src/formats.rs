//! InnerTube player JSON and format selection.

use serde::Deserialize;

use crate::error::Error;

const MILLIS_PER_SECOND: f64 = 1_000.0;
const PLAYABLE_STATUS: &str = "OK";
const OTF_STREAM_TYPE: &str = "FORMAT_STREAM_TYPE_OTF";
const AUDIO_CODECS: [&str; 3] = ["mp4a", "opus", "vorbis"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlayerResponse {
    #[serde(default)]
    playability_status: Option<Playability>,
    #[serde(default)]
    streaming_data: Option<StreamingData>,
    #[serde(default)]
    video_details: Option<VideoDetails>,
}

#[derive(Debug, Deserialize)]
struct Playability {
    #[serde(default)]
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StreamingData {
    #[serde(default)]
    formats: Option<Vec<RawFormat>>,
    #[serde(default)]
    adaptive_formats: Option<Vec<RawFormat>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VideoDetails {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    length_seconds: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFormat {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    signature_cipher: Option<String>,
    #[serde(default)]
    mime_type: Option<String>,
    #[serde(default)]
    bitrate: Option<u64>,
    #[serde(default)]
    average_bitrate: Option<u64>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    target_duration_sec: Option<u32>,
    #[serde(default, rename = "type")]
    stream_type: Option<String>,
    #[serde(default)]
    audio_quality: Option<String>,
    #[serde(default)]
    drm_families: Option<serde_json::Value>,
    #[serde(default)]
    approx_duration_ms: Option<serde_json::Value>,
}

/// Where a format is served: a ready url, or a `signatureCipher` query whose `s` the player must sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaUrl<'a> {
    Plain(&'a str),
    Ciphered(&'a str),
}

#[derive(Debug)]
pub(crate) struct Stream<'a> {
    pub url: MediaUrl<'a>,
    pub height: u32,
    pub bitrate: u64,
    pub has_video: bool,
    pub has_audio: bool,
}

/// A muxed format (`audio` is `None`) or an adaptive video with its audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Choice<'a> {
    pub video: MediaUrl<'a>,
    pub audio: Option<MediaUrl<'a>>,
}

#[derive(Debug)]
pub(crate) struct PlayerMeta {
    pub title: Option<String>,

    /// Seconds.
    pub duration: Option<f64>,
}

impl PlayerResponse {
    /// `Error::Unplayable` when YouTube gave a playability status other than `OK`.
    pub(crate) fn ensure_playable(&self) -> Result<(), Error> {
        let status = self.playability_status.as_ref().and_then(|playability| playability.status.as_deref());

        match status {
            None | Some(PLAYABLE_STATUS) => Ok(()),
            Some(_) => Err(Error::Unplayable),
        }
    }

    #[must_use]
    pub(crate) fn meta(&self) -> PlayerMeta {
        let details = self.video_details.as_ref();
        let title = details.and_then(|details| details.title.clone());
        let length = details.and_then(|details| json_f64(details.length_seconds.as_ref()));
        let duration = length.or_else(|| self.raw_formats().find_map(RawFormat::duration_seconds));

        PlayerMeta { title, duration }
    }

    /// Formats with a url or a `signatureCipher`; live and DRM formats are left out.
    #[must_use]
    pub(crate) fn streams(&self) -> Vec<Stream<'_>> {
        self.raw_formats().filter_map(RawFormat::to_stream).collect()
    }

    fn raw_formats(&self) -> impl Iterator<Item = &RawFormat> {
        let data = self.streaming_data.as_ref();
        let muxed = data.and_then(|data| data.formats.as_deref()).unwrap_or_default();
        let adaptive = data.and_then(|data| data.adaptive_formats.as_deref()).unwrap_or_default();

        muxed.iter().chain(adaptive)
    }
}

impl RawFormat {
    fn is_skipped(&self) -> bool {
        let is_live = self.target_duration_sec.is_some();
        let is_otf = self.stream_type.as_deref() == Some(OTF_STREAM_TYPE);
        let has_drm = self.drm_families.is_some();

        is_live || is_otf || has_drm
    }

    fn to_stream(&self) -> Option<Stream<'_>> {
        if self.is_skipped() {
            return None;
        }

        let url = self.media_url()?;
        let mime = self.mime_type.as_deref().unwrap_or_default();
        let has_video = mime.starts_with("video/");
        let has_audio = mime.starts_with("audio/") || self.audio_quality.is_some() || codecs_have_audio(mime);

        if !has_video && !has_audio {
            return None;
        }

        let bitrate = self.average_bitrate.or(self.bitrate).unwrap_or_default();
        let height = self.height.unwrap_or_default();

        Some(Stream { url, height, bitrate, has_video, has_audio })
    }

    fn media_url(&self) -> Option<MediaUrl<'_>> {
        if let Some(url) = self.url.as_deref() {
            return Some(MediaUrl::Plain(url));
        }

        self.signature_cipher.as_deref().map(MediaUrl::Ciphered)
    }

    fn duration_seconds(&self) -> Option<f64> {
        json_f64(self.approx_duration_ms.as_ref()).map(|millis| millis / MILLIS_PER_SECOND)
    }
}

/// The best adaptive video with the best audio, or a muxed format when it is at least as tall.
pub(crate) fn pick<'a>(streams: &[Stream<'a>]) -> Result<Choice<'a>, Error> {
    let best_muxed = best_by(streams, |stream| stream.has_video && stream.has_audio, by_height_then_bitrate);
    let best_video = best_by(streams, |stream| stream.has_video && !stream.has_audio, by_height_then_bitrate);
    let best_audio = best_by(streams, |stream| stream.has_audio && !stream.has_video, |stream| stream.bitrate);

    let adaptive = best_video.zip(best_audio);
    let tall_muxed = best_muxed.filter(|muxed| adaptive.is_none_or(|(video, _)| muxed.height >= video.height));

    if let Some(muxed) = tall_muxed {
        return Ok(Choice { video: muxed.url, audio: None });
    }

    let (video, audio) = adaptive.ok_or(Error::NoFormats)?;

    Ok(Choice { video: video.url, audio: Some(audio.url) })
}

/// The first stream with the highest `rank` among those `is_wanted` keeps.
fn best_by<'s, 'a, K: Ord>(
    streams: &'s [Stream<'a>],
    is_wanted: impl Fn(&Stream<'a>) -> bool,
    rank: impl Fn(&Stream<'a>) -> K,
) -> Option<&'s Stream<'a>> {
    let mut best: Option<&Stream<'a>> = None;

    for stream in streams.iter().filter(|stream| is_wanted(stream)) {
        if best.is_none_or(|best| rank(stream) > rank(best)) {
            best = Some(stream);
        }
    }

    best
}

fn by_height_then_bitrate(stream: &Stream<'_>) -> (u32, u64) {
    (stream.height, stream.bitrate)
}

fn codecs_have_audio(mime: &str) -> bool {
    let Some((_, codecs)) = mime.split_once("codecs=") else { return false };

    AUDIO_CODECS.iter().any(|codec| codecs.contains(codec))
}

/// A JSON number, or a string holding one, as InnerTube writes lengths.
fn json_f64(value: Option<&serde_json::Value>) -> Option<f64> {
    match value? {
        serde_json::Value::Number(number) => number.as_f64(),
        serde_json::Value::String(text) => text.parse().ok(),
        serde_json::Value::Null
        | serde_json::Value::Bool(_)
        | serde_json::Value::Array(_)
        | serde_json::Value::Object(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(url: &str, height: u32, bitrate: u64, has_video: bool, has_audio: bool) -> Stream<'_> {
        Stream { url: MediaUrl::Plain(url), height, bitrate, has_video, has_audio }
    }

    #[test]
    fn prefers_taller_adaptive_video_over_muxed() {
        let streams = [
            stream("muxed", 360, 500, true, true),
            stream("v720", 720, 1_000, true, false),
            stream("v1080", 1_080, 2_000, true, false),
            stream("a128", 0, 128, false, true),
            stream("a64", 0, 64, false, true),
        ];

        let choice = pick(&streams).unwrap();

        assert_eq!(choice, Choice { video: MediaUrl::Plain("v1080"), audio: Some(MediaUrl::Plain("a128")) });
    }

    #[test]
    fn keeps_muxed_when_as_tall() {
        let streams = [
            stream("muxed", 720, 500, true, true),
            stream("v720", 720, 1_000, true, false),
            stream("a", 0, 1, false, true),
        ];

        let choice = pick(&streams).unwrap();

        assert_eq!(choice, Choice { video: MediaUrl::Plain("muxed"), audio: None });
    }

    #[test]
    fn equal_rank_keeps_the_first() {
        let streams = [stream("first", 720, 1_000, true, true), stream("second", 720, 1_000, true, true)];

        let choice = pick(&streams).unwrap();

        assert_eq!(choice.video, MediaUrl::Plain("first"));
    }

    #[test]
    fn nothing_to_pick() {
        assert!(matches!(pick(&[]), Err(Error::NoFormats)));
    }

    #[test]
    fn length_reads_numbers_and_strings() {
        let number = serde_json::json!(12.5);
        let text = serde_json::json!("120");

        assert_eq!(json_f64(Some(&number)), Some(12.5));
        assert_eq!(json_f64(Some(&text)), Some(120.0));
        assert_eq!(json_f64(Some(&serde_json::Value::Null)), None);
    }
}
