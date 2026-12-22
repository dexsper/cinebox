//! Values that cross the boundary as text.

use cinebox_player::{Track, TrackKind};

/// `VideoPlayer.tracks()`: one `kind`, `id`, `selected`, `language`, `label`
/// line per track, tab-separated. Lines this side cannot read are skipped.
pub(crate) fn parse_tracks(lines: &str) -> Vec<Track> {
    lines.lines().filter_map(parse_track).collect()
}

/// The headers `VideoPlayer.load` takes: one `Name: value` line each.
pub(crate) fn request_headers(headers: &[String]) -> String {
    headers.join("\n")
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
