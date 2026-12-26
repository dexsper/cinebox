//! Port of the release-name decoder (`general()`).

use std::sync::LazyLock;

use regex::Regex;

/// Structured fields extracted from a torrent title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleInfo {
    /// Seasons covered. Defaults to `[1]` when the title has none.
    pub seasons: Vec<u32>,
    /// The title names its seasons, so [`Self::seasons`] is not the default.
    pub seasons_named: bool,
    pub episodes: Option<EpisodeSpan>,
    pub year: Option<u16>,
    pub quality: Option<SourceQuality>,
    pub hdr: Option<Hdr>,
    pub resolution: Option<Resolution>,
    pub codec: Option<Codec>,
    pub edition: Option<Edition>,
}

impl Default for TitleInfo {
    fn default() -> Self {
        Self {
            seasons: vec![1],
            seasons_named: false,
            episodes: None,
            year: None,
            quality: None,
            hdr: None,
            resolution: None,
            codec: None,
            edition: None,
        }
    }
}

impl TitleInfo {
    /// `"1"` or `"1-2"` for UI tags.
    #[must_use]
    pub fn season_label(&self) -> String {
        match self.seasons.as_slice() {
            [] => String::from("1"),
            [one] => one.to_string(),
            [first, .., last] => format!("{first}-{last}"),
        }
    }
}

/// Inclusive episode range shown on a row (`1-7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpisodeSpan {
    pub from: u32,
    pub to: u32,
}

/// Source encode, longest token first so `WEB-DLRip` wins over `WEB-DL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceQuality {
    /// The disc's own video, untouched: `BDRemux`, `Blu-Ray Remux`.
    Remux,
    WebDlRip,
    WebDl,
    WebRip,
    Web,
    BluRay,
    BdRip,
    HdRip,
    Hdtv,
    DvdRip,
    Dvd,
    Cam,
    Ts,
}

impl SourceQuality {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Remux => "Remux",
            Self::WebDlRip => "WEB-DLRip",
            Self::WebDl => "WEB-DL",
            Self::WebRip => "WEBRip",
            Self::Web => "WEB",
            Self::BluRay => "BluRay",
            Self::BdRip => "BDRip",
            Self::HdRip => "HDRip",
            Self::Hdtv => "HDTV",
            Self::DvdRip => "DVDRip",
            Self::Dvd => "DVD",
            Self::Cam => "CAM",
            Self::Ts => "TS",
        }
    }
}

/// Video codec in the release name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Hevc,
    Avc,
}

impl Codec {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hevc => "HEVC",
            Self::Avc => "AVC",
        }
    }
}

/// A cut other than the theatrical one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edition {
    Imax,
    Extended,
    DirectorsCut,
}

/// HDR flavour in the release name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hdr {
    Hdr,
    DolbyVision,
}

/// Parsed resolution band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    Uhd,
    Qhd,
    Fhd,
    Hd,
    Sd,
    Ld,
}

impl Resolution {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Uhd => "4K",
            Self::Qhd => "2K",
            Self::Fhd => "FHD",
            Self::Hd => "HD",
            Self::Sd => "SD",
            Self::Ld => "LD",
        }
    }

    /// Higher is sharper. Used to rank against the player default.
    #[must_use]
    pub const fn rank(self) -> i32 {
        match self {
            Self::Uhd => 3,
            Self::Qhd | Self::Fhd => 2,
            Self::Hd => 1,
            Self::Sd | Self::Ld => 0,
        }
    }
}

/// Decode season / episodes / year / quality / HDR / resolution from a release name.
#[must_use]
pub fn parse_title(title: &str) -> TitleInfo {
    if title.is_empty() {
        return TitleInfo::default();
    }

    parse_title_lower(title, &title.to_lowercase())
}

/// [`parse_title`] for a title the caller has already lowercased.
pub(crate) fn parse_title_lower(title: &str, lower: &str) -> TitleInfo {
    if title.is_empty() {
        return TitleInfo::default();
    }

    let named = seasons(title);
    TitleInfo {
        seasons_named: named.is_some(),
        seasons: named.unwrap_or_else(|| vec![1]),
        episodes: episodes(title),
        year: year(title),
        quality: source_quality(lower),
        hdr: hdr(lower),
        resolution: resolution(lower),
        codec: codec(lower),
        edition: edition(lower),
    }
}

fn seasons(title: &str) -> Option<Vec<u32>> {
    static RANGE: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [
            re(r"\[S(\d{1,2})[-–](\d{1,2})\]"),
            re(r"(?i)(?:сезон|season)\s*(\d{1,2})[-–](\d{1,2})"),
            re(r"(?i)(\d{1,2})[-–](\d{1,2})\s*(?:сезон|season)"),
        ]
    });
    static SINGLE: LazyLock<[Regex; 7]> = LazyLock::new(|| {
        [
            re(r"(?i)(\d+)\s*(?:сезон|season)"),
            re(r"(?i)(?:сезон|season):?\s*(\d{1,2})"),
            re(r"(?i)(\d{1,2})(?:st|nd|rd|th)?\s+season"),
            re(r"(?i)(?:тв|tv)-(\d+)"),
            re(r"(?i)\b(\d{1,2})x\d{1,2}"),
            re(r"(?i)\bs(\d{1,2})e"),
            re(r"(?i)\bs(\d{1,2})\b"),
        ]
    });

    if let Some((from, to)) = first_pair(RANGE.as_slice(), title) {
        let lo = from.min(to);
        let hi = from.max(to);
        return Some((lo..=hi).collect());
    }

    first_one(SINGLE.as_slice(), title).map(|n| vec![n])
}

fn episodes(title: &str) -> Option<EpisodeSpan> {
    static NX: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\d{1,2}x(\d{1,2})[-–](\d{1,2})"));
    static RANGE: LazyLock<[Regex; 8]> = LazyLock::new(|| {
        [
            re(r"(?i)(\d+)\s*[-–]\s*(\d+)\s*(?:серия|episode)"),
            re(r"(?i)(\d{1,3})[-–](\d{1,3})\s*серии"),
            re(r"(?i)[\[(](\d{1,3})\s*[-–](\d{1,3})\s*(?:из|з|of)\s*(\d{1,3})"),
            re(r"(?i)[\[(](\d{1,3})\s*[-–]\s*(?:из|з|of)\s*(\d{1,3})"),
            re(r"(?i)[\[(](\d{1,3})\s*(?:из|з|of)\s*(\d{1,3})[\])]"),
            re(r"(?i)e(\d{1,3})\s*[-–]\s*(?:(?:из|з|of)\s+)?(\d{1,3})"),
            re(r"(?i)(?:серии|серія|episodes)\s*(\d{1,3})\s*(?:(?:из|з|of)\s+)?(\d{1,3})"),
            re(r"(?i)(?:серии|episodes):\s*(\d+)[-–](\d+)"),
        ]
    });
    // `true`: the number counts episodes out (`[25 of 25]`), else it is one episode (`S01E05`).
    static SINGLE: LazyLock<[(Regex, bool); 6]> = LazyLock::new(|| {
        [
            (re(r"(?i)\bs\d{1,2}e(\d+)"), false),
            (re(r"(?i)\d{1,2}x(\d{1,2})\b"), false),
            (re(r"(?i)\be(\d{1,2})\b"), false),
            (re(r"(?i)[\[(](\d{1,2})\s+(?:из|з|of)\s+\d{1,2}[\])]"), true),
            (re(r"(?i)(\d{1,2})\s+(?:из|з|of)\s+\d{1,2}"), true),
            (re(r"(?i)(\d+)\s*(?:серия|episode)"), false),
        ]
    });

    if let Some((from, to)) = pair(&NX, title) {
        return Some(EpisodeSpan { from, to });
    }
    if let Some((a, b)) = first_pair(RANGE.as_slice(), title)
        && !(a >= 1900 && b >= 1900)
    {
        return Some(span_from_range(a, b));
    }
    let (to, counted) = SINGLE.iter().find_map(|(re, counted)| one(re, title).map(|n| (n, *counted)))?;
    let from = if counted { 1 } else { to };

    Some(EpisodeSpan { from, to })
}

fn span_from_range(a: u32, b: u32) -> EpisodeSpan {
    if a == b {
        EpisodeSpan { from: 1, to: b }
    } else if a > 1 {
        EpisodeSpan { from: 1, to: a }
    } else {
        EpisodeSpan { from: a, to: b }
    }
}

fn year(title: &str) -> Option<u16> {
    static RE: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [re(r"\(((?:19|20)\d{2})[-–](?:19|20)\d{2}\)"), re(r"\(((?:19|20)\d{2})\)"), re(r"\b((?:19|20)\d{2})\b")]
    });
    first_one(RE.as_slice(), title).and_then(|y| u16::try_from(y).ok())
}

/// Longest token first; a match must not continue with a letter (`WEB-DL` ≠ `WEB-DLRip`).
/// `lower` is the release name already lowercased.
fn source_quality(lower: &str) -> Option<SourceQuality> {
    const TOKENS: &[(SourceQuality, &[&str])] = &[
        (SourceQuality::Remux, &["remux"]),
        (SourceQuality::WebDlRip, &["web-dlrip", "webdlrip"]),
        (SourceQuality::WebDl, &["web-dl", "webdl"]),
        (SourceQuality::WebRip, &["webrip"]),
        (SourceQuality::Web, &["web"]),
        (SourceQuality::BluRay, &["blu-ray", "bluray"]),
        (SourceQuality::BdRip, &["bdrip"]),
        (SourceQuality::HdRip, &["hdrip"]),
        (SourceQuality::Hdtv, &["hdtv"]),
        (SourceQuality::DvdRip, &["dvdrip"]),
        (SourceQuality::Dvd, &["dvd"]),
        (SourceQuality::Cam, &["cam"]),
        (SourceQuality::Ts, &["ts"]),
    ];
    TOKENS.iter().find(|(_, needles)| needles.iter().any(|needle| token_at(lower, needle))).map(|(quality, _)| *quality)
}

fn codec(lower: &str) -> Option<Codec> {
    if contains_any(lower, &["hevc", "h.265", "h265", "x265"]) {
        return Some(Codec::Hevc);
    }

    if contains_any(lower, &["avc", "h.264", "h264", "x264"]) {
        return Some(Codec::Avc);
    }

    None
}

fn edition(lower: &str) -> Option<Edition> {
    if lower.contains("imax") {
        return Some(Edition::Imax);
    }

    if contains_any(lower, &["director's cut", "directors cut", "режиссёрск", "режиссерск"]) {
        return Some(Edition::DirectorsCut);
    }

    if contains_any(lower, &["extended", "расширенн"]) {
        return Some(Edition::Extended);
    }

    None
}

fn hdr(lower: &str) -> Option<Hdr> {
    if lower.contains("dolby vision") {
        return Some(Hdr::DolbyVision);
    }

    // `HDRip` and `HDRezka` only begin with it; `HDR10+` is one too.
    let mut marks = lower.match_indices("hdr");
    let is_hdr = marks.any(|(at, mark)| is_word_end(&lower[at + mark.len()..]));

    is_hdr.then_some(Hdr::Hdr)
}

/// `lower` is the release name already lowercased.
fn resolution(lower: &str) -> Option<Resolution> {
    const TOKENS: &[(Resolution, &[&str])] = &[
        (Resolution::Uhd, &["2160p", "2160р", "4k", "uhd", "ultrahd"]),
        (Resolution::Qhd, &["1440p"]),
        (Resolution::Fhd, &["1080p", "1080р", "fullhd"]),
        (Resolution::Hd, &["720p", "720р"]),
        (Resolution::Sd, &["480p"]),
        (Resolution::Ld, &["360p"]),
    ];

    TOKENS.iter().find(|(_, needles)| contains_any(lower, needles)).map(|(band, _)| *band)
}

pub(crate) fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

fn token_at(haystack: &str, needle: &str) -> bool {
    let Some(pos) = haystack.find(needle) else {
        return false;
    };

    is_word_end(&haystack[pos + needle.len()..])
}

/// `rest` is what follows a word: a digit or a sign may, a letter would make it another word.
fn is_word_end(rest: &str) -> bool {
    !rest.starts_with(|next: char| next.is_ascii_alphabetic())
}

/// IEC-ish size label (1024-based), same spirit as the JS helper.
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "the label shows at most one decimal")]
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    let n = bytes as f64;
    if n >= KIB * KIB * KIB {
        return format!("{:.1} GB", n / (KIB * KIB * KIB));
    }

    if n >= KIB * KIB {
        return format!("{:.0} MB", n / (KIB * KIB));
    }

    if n >= KIB {
        return format!("{:.0} KB", n / KIB);
    }

    format!("{bytes} B")
}

/// Infohash from a magnet (`btih:`) when present.
#[must_use]
pub fn infohash(link: &str) -> Option<String> {
    let lower = link.to_ascii_lowercase();
    let rest = lower.split("btih:").nth(1)?;
    let hash: String = rest.chars().take_while(char::is_ascii_alphanumeric).collect();
    (hash.len() == 40 || hash.len() == 32).then_some(hash)
}

fn re(pattern: &'static str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|error| panic!("title regex {pattern}: {error}"))
}

fn first_one(patterns: &[Regex], title: &str) -> Option<u32> {
    patterns.iter().find_map(|re| one(re, title))
}

fn first_pair(patterns: &[Regex], title: &str) -> Option<(u32, u32)> {
    patterns.iter().find_map(|re| pair(re, title))
}

fn one(re: &Regex, title: &str) -> Option<u32> {
    re.captures(title)?.get(1)?.as_str().parse().ok()
}

fn pair(re: &Regex, title: &str) -> Option<(u32, u32)> {
    let caps = re.captures(title)?;
    Some((caps.get(1)?.as_str().parse().ok()?, caps.get(2)?.as_str().parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seasons_episodes_year_quality() {
        let a = parse_title("Show 4 сезон 04x01-07 из 10 1080p WEB-DLRip");
        assert_eq!(a.seasons, vec![4]);
        assert_eq!(a.episodes, Some(EpisodeSpan { from: 1, to: 7 }));
        assert_eq!(a.resolution, Some(Resolution::Fhd));
        assert_eq!(a.quality, Some(SourceQuality::WebDlRip));

        let b = parse_title("Show [S01-02] (2022-2023) 2160p HDR");
        assert_eq!(b.seasons, vec![1, 2]);
        assert_eq!(b.season_label(), "1-2");
        assert_eq!(b.year, Some(2022));
        assert_eq!(b.resolution, Some(Resolution::Uhd));
        assert_eq!(b.hdr, Some(Hdr::Hdr));

        let c = parse_title("Movie (2024) WEB-DL 720p");
        assert_eq!(c.seasons, vec![1]);
        assert_eq!(c.year, Some(2024));
        assert_eq!(c.quality, Some(SourceQuality::WebDl));
        assert_eq!(c.resolution, Some(Resolution::Hd));
    }

    #[test]
    fn one_episode_is_not_a_range() {
        let single = parse_title("Слово пацана / 1 сезон 5 серия [2023]");
        assert_eq!(single.episodes, Some(EpisodeSpan { from: 5, to: 5 }));
        assert!(single.seasons_named);

        let full_run = parse_title("Атака титанов [TV] [25 из 25] [2013]");
        assert_eq!(full_run.episodes, Some(EpisodeSpan { from: 1, to: 25 }));
        assert!(!full_run.seasons_named);
    }

    #[test]
    fn remux_codec_and_edition() {
        let remux = parse_title("Аватар (Расширенная версия) / Avatar / 2009 / Blu-Ray Remux (1080p) AVC");
        assert_eq!(remux.quality, Some(SourceQuality::Remux));
        assert_eq!(remux.codec, Some(Codec::Avc));
        assert_eq!(remux.edition, Some(Edition::Extended));

        let rip = parse_title("Оппенгеймер / Oppenheimer (IMAX) / 2023 / BDRip [H.265/2160p]");
        assert_eq!(rip.quality, Some(SourceQuality::BdRip));
        assert_eq!(rip.codec, Some(Codec::Hevc));
        assert_eq!(rip.edition, Some(Edition::Imax));
    }

    #[test]
    fn web_dl_does_not_steal_web_dlrip() {
        let info = parse_title("Film WEB-DLRip");
        assert_eq!(info.quality, Some(SourceQuality::WebDlRip));
    }

    #[test]
    fn empty_title_falls_back_to_defaults() {
        let info = parse_title("");

        assert_eq!(info, TitleInfo::default());
        assert_eq!(info.seasons, vec![1]);
        assert_eq!(info.season_label(), "1");
    }

    #[test]
    fn year_range_is_not_an_episode_span() {
        let info = parse_title("Сериал (2020-2023) 1080p");

        assert_eq!(info.year, Some(2020));
        assert_eq!(info.episodes, None);
    }

    #[test]
    fn cyrillic_resolution_letter_is_recognized() {
        // "р" here is Cyrillic, common in RuTracker titles.
        let info = parse_title("Фильм 1080р HDR");

        assert_eq!(info.resolution, Some(Resolution::Fhd));
        assert_eq!(info.hdr, Some(Hdr::Hdr));
    }

    #[test]
    fn cyrillic_season_and_episode_words() {
        let info = parse_title("Тьма / Dark [Сезон: 2, Серии: 1-8 из 8] WEBRip");

        assert_eq!(info.seasons, vec![2]);
        assert_eq!(info.episodes, Some(EpisodeSpan { from: 1, to: 8 }));
        assert_eq!(info.quality, Some(SourceQuality::WebRip));
    }

    #[test]
    fn season_range_reversed_bounds_are_normalized() {
        let info = parse_title("Show [S05-03]");

        assert_eq!(info.seasons, vec![3, 4, 5]);
        assert_eq!(info.season_label(), "3-5");
    }

    #[test]
    fn a_word_that_only_begins_with_hdr_is_not_hdr() {
        for name in ["Dune 1080p WEB-DL | HDRezka Studio", "Dune (2021) HDRip", "Дюна HDRip-AVC | HDrezka"] {
            assert_eq!(parse_title(name).hdr, None, "{name}");
        }

        for name in ["Dune HDRezka 2160p HDR", "Dune.2160p.HDR10+.HDRezka", "Dune 4KHDR HDRezka", "Dune [HDR]"] {
            assert_eq!(parse_title(name).hdr, Some(Hdr::Hdr), "{name}");
        }
    }

    #[test]
    fn dolby_vision_beats_plain_hdr() {
        let info = parse_title("Movie 2160p Dolby Vision HDR");

        assert_eq!(info.hdr, Some(Hdr::DolbyVision));
    }

    #[test]
    fn size_and_hash() {
        assert_eq!(format_bytes(1024), "1 KB");
        assert_eq!(
            infohash("magnet:?xt=urn:btih:ABCDEF0123456789ABCDEF0123456789ABCDEF01&dn=x").as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef01")
        );
        assert_eq!(infohash("http://example/file.torrent"), None);
    }
}
