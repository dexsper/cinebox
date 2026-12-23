//! Full media card and person page payloads.

use std::ops::RangeInclusive;

use crate::catalog::{CatalogItem, normalize_tmdb_path};
use crate::ids::{MediaKind, TmdbId};
use crate::typograph;
use serde::{Deserialize, Serialize};

/// Latin (basic, Latin-1, Extended-A and B, Extended Additional) and Cyrillic letters.
const RELEASE_SCRIPTS: [RangeInclusive<char>; 4] =
    ['A'..='z', '\u{00C0}'..='\u{024F}', '\u{1E00}'..='\u{1EFF}', '\u{0400}'..='\u{052F}'];

/// YouTube (or other) trailer/teaser from TMDB `videos`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trailer {
    pub name: String,
    pub youtube_key: String,
}

impl Trailer {
    /// Watch URL. Only YouTube keys are stored.
    #[must_use]
    pub fn watch_url(&self) -> String {
        format!("https://www.youtube.com/watch?v={}", self.youtube_key)
    }

    /// 16:9 cover; `hqdefault` pads it to 4:3 with black bars.
    #[must_use]
    pub fn thumbnail_url(&self) -> String {
        format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", self.youtube_key)
    }
}

/// Cast or crew member shown on a media card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditPerson {
    pub id: TmdbId,
    pub name: String,
    pub role: String,
    pub profile_path: Option<String>,
}

/// Full movie/TV card
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaDetails {
    pub id: TmdbId,
    pub kind: MediaKind,
    pub title: String,
    pub original_title: Option<String>,
    /// The original title in Latin letters (TMDB romaji or romanization), if TMDB lists one.
    #[serde(default)]
    pub romanized_title: Option<String>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    pub original_language: Option<String>,
    pub tagline: Option<String>,
    pub overview: Option<String>,
    pub year: Option<u16>,
    pub released: Option<String>,
    pub status: Option<String>,
    pub runtime_minutes: Option<u32>,
    pub number_of_seasons: Option<u32>,
    pub number_of_episodes: Option<u32>,
    pub certification: Option<String>,
    pub vote: Option<f32>,
    pub budget: Option<u64>,
    pub genre_ids: Vec<u32>,
    pub genres: Vec<String>,
    pub countries: Vec<String>,
    pub poster_path: Option<String>,
    pub backdrop_path: Option<String>,
    pub directors: Vec<CreditPerson>,
    pub cast: Vec<CreditPerson>,
    pub collection: Vec<CatalogItem>,
    pub recommendations: Vec<CatalogItem>,
    pub similar: Vec<CatalogItem>,
    pub trailers: Vec<Trailer>,
}

impl MediaDetails {
    /// Year and production countries shown above the title.
    #[must_use]
    pub fn head_line(&self) -> String {
        let mut parts = Vec::new();
        if let Some(year) = self.year {
            parts.push(year.to_string());
        }

        if !self.countries.is_empty() {
            parts.push(self.countries.iter().take(5).cloned().collect::<Vec<_>>().join(" | "));
        }

        parts.join(", ")
    }

    /// Jackett/Prowlarr anime category (TMDB animation + ja/zh).
    #[must_use]
    pub fn is_anime(&self) -> bool {
        const ANIMATION: u32 = 16;

        if !matches!(self.original_language.as_deref(), Some("ja" | "zh")) {
            return false;
        }

        self.genre_ids.contains(&ANIMATION)
    }

    /// Default indexer query: the original title, or for an original in a script trackers do not name releases in
    /// (Japanese, Korean, Chinese), its romanization or else the localized title. The year is a separate Jackett param.
    #[must_use]
    pub fn torrent_query(&self) -> String {
        let original = self.original_title.as_deref().filter(|s| !s.is_empty()).unwrap_or(&self.title);
        if is_release_script(original) {
            return original.to_owned();
        }

        let fallbacks = [self.romanized_title.as_deref(), Some(self.title.as_str())];
        let found = fallbacks.into_iter().flatten().find(|title| is_release_script(title));

        found.unwrap_or(original).to_owned()
    }

    /// Poster / backdrop / credit / related paths for the image cache.
    #[must_use]
    pub fn image_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        push_path(&mut paths, self.poster_path.as_deref());
        push_path(&mut paths, self.backdrop_path.as_deref());

        let people = self.directors.iter().chain(self.cast.iter());
        for person in people {
            push_path(&mut paths, person.profile_path.as_deref());
        }

        let items = self.collection.iter().chain(&self.recommendations).chain(&self.similar);

        for item in items {
            push_path(&mut paths, item.poster_path.as_deref());
        }

        paths
    }

    /// Apply typography to the overview only (long TMDB copy).
    pub fn apply_typography(&mut self) {
        let Some(overview) = &mut self.overview else {
            return;
        };

        *overview = typograph(overview);
    }
}

/// Person page: bio + combined credits grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PersonDetails {
    pub id: TmdbId,
    pub name: String,
    pub biography: Option<String>,
    pub birthday: Option<String>,
    pub place_of_birth: Option<String>,
    pub profile_path: Option<String>,
    pub credits: Vec<CatalogItem>,
}

impl PersonDetails {
    /// Profile and credit poster paths for the image cache.
    #[must_use]
    pub fn image_paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        push_path(&mut paths, self.profile_path.as_deref());

        for item in &self.credits {
            push_path(&mut paths, item.poster_path.as_deref());
        }

        paths
    }

    /// Apply typography to the biography only (long TMDB copy).
    pub fn apply_typography(&mut self) {
        let Some(biography) = &mut self.biography else {
            return;
        };

        *biography = typograph(biography);
    }
}

/// Whether every letter of `title` is Latin or Cyrillic. Release names carry such a title next to a Japanese,
/// Korean or Chinese original (`Монолог фармацевта / Kusuriya no Hitorigoto`), so a query in the original
/// script matches nothing.
fn is_release_script(title: &str) -> bool {
    let mut letters = title.chars().filter(|ch| ch.is_alphabetic());

    letters.all(|ch| RELEASE_SCRIPTS.iter().any(|range| range.contains(&ch)))
}

fn push_path(paths: &mut Vec<String>, raw: Option<&str>) {
    let Some(path) = normalize_tmdb_path(raw) else {
        return;
    };

    if paths.contains(&path) {
        return;
    }

    paths.push(path);
}

/// Map MPAA / TV parental codes to an age mark (`13+`). Other labels pass through.
#[must_use]
pub fn decode_certification(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mapped = match trimmed.to_ascii_uppercase().as_str() {
        "G" | "TV-G" => "3+",
        "PG" | "TV-PG" => "6+",
        "PG-13" => "13+",
        "TV-14" => "14+",
        "R" | "TV-MA" => "17+",
        "NC-17" => "18+",
        "TV-Y" => "0+",
        "TV-Y7" | "TV-Y7-FV" => "7+",
        _ => trimmed,
    };

    Some(mapped.to_owned())
}

/// Format a TMDB budget/revenue if it is present and positive.
#[must_use]
pub fn format_money(amount: u64) -> String {
    let digits = amount.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    out.push('$');

    let head = digits.len() % 3;
    let mut i = 0;
    if head != 0 {
        out.push_str(&digits[..head]);
        i = head;
    }

    while i < digits.len() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&digits[i..i + 3]);
        i += 3;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_and_certification() {
        assert_eq!(format_money(12_000_000), "$12,000,000");
        assert_eq!(format_money(100), "$100");
        assert_eq!(decode_certification("PG-13").as_deref(), Some("13+"));
        assert_eq!(decode_certification("TV-MA").as_deref(), Some("17+"));
        assert_eq!(decode_certification("16+").as_deref(), Some("16+"));
        assert_eq!(decode_certification("  ").as_deref(), None);
    }

    #[test]
    fn head_line_and_query() {
        let details = MediaDetails {
            id: TmdbId::new(1),
            kind: MediaKind::Movie,
            title: String::from("Dune"),
            original_title: None,
            romanized_title: None,
            imdb_id: None,
            original_language: None,
            tagline: None,
            overview: None,
            year: Some(2021),
            released: Some(String::from("2021-10-22")),
            status: Some(String::from("Released")),
            runtime_minutes: Some(155),
            number_of_seasons: None,
            number_of_episodes: None,
            certification: None,
            vote: Some(8.1),
            budget: None,
            genre_ids: Vec::new(),
            genres: vec![String::from("Sci-Fi"), String::from("Adventure")],
            countries: vec![String::from("United States")],
            poster_path: None,
            backdrop_path: None,
            directors: Vec::new(),
            cast: Vec::new(),
            collection: Vec::new(),
            recommendations: Vec::new(),
            similar: Vec::new(),
            trailers: vec![Trailer { name: String::from("Official"), youtube_key: String::from("abc") }],
        };

        assert_eq!(details.head_line(), "2021, United States");
        assert_eq!(details.torrent_query(), "Dune");
        assert!(!details.is_anime());

        assert_eq!(details.trailers[0].watch_url(), "https://www.youtube.com/watch?v=abc");
    }

    #[test]
    fn apply_typography_only_touches_overview() {
        let mut details = MediaDetails {
            id: TmdbId::new(1),
            kind: MediaKind::Movie,
            title: String::from("The \"Matrix\""),
            original_title: Some(String::from("The Matrix")),
            romanized_title: None,
            imdb_id: None,
            original_language: None,
            tagline: Some(String::from("Welcome to the real world.")),
            overview: Some(String::from("A - B wait...")),
            year: Some(1999),
            released: None,
            status: None,
            runtime_minutes: None,
            number_of_seasons: None,
            number_of_episodes: None,
            certification: None,
            vote: None,
            budget: None,
            genre_ids: Vec::new(),
            genres: Vec::new(),
            countries: Vec::new(),
            poster_path: None,
            backdrop_path: None,
            directors: Vec::new(),
            cast: vec![CreditPerson {
                id: TmdbId::new(2),
                name: String::from("Keanu Reeves"),
                role: String::from("Neo"),
                profile_path: None,
            }],
            collection: Vec::new(),
            recommendations: Vec::new(),
            similar: Vec::new(),
            trailers: Vec::new(),
        };

        details.apply_typography();

        assert_eq!(details.title, "The \"Matrix\"");
        assert_eq!(details.tagline.as_deref(), Some("Welcome to the real world."));
        assert_eq!(details.cast[0].name, "Keanu Reeves");
        assert_eq!(details.cast[0].role, "Neo");

        let Some(overview) = details.overview.as_deref() else {
            panic!("overview");
        };

        assert_ne!(overview, "A - B wait...");
        assert!(overview.contains('\u{2014}') || overview.contains('…'), "{overview:?}");
    }

    #[test]
    fn details_cached_without_an_imdb_id_still_load() {
        let cached = r#"{
            "id": 603,
            "kind": "movie",
            "title": "The Matrix",
            "original_title": null,
            "romanized_title": null,
            "original_language": "en",
            "tagline": null,
            "overview": null,
            "year": 1999,
            "released": "1999-03-31",
            "status": "Released",
            "runtime_minutes": 136,
            "number_of_seasons": null,
            "number_of_episodes": null,
            "certification": null,
            "vote": null,
            "budget": null,
            "genre_ids": [28],
            "genres": ["Action"],
            "countries": [],
            "poster_path": null,
            "backdrop_path": null,
            "directors": [],
            "cast": [],
            "collection": [],
            "recommendations": [],
            "similar": [],
            "trailers": []
        }"#;

        let details: MediaDetails = serde_json::from_str(cached).unwrap();

        assert_eq!(details.id, TmdbId::new(603));
        assert_eq!(details.imdb_id, None);
    }
}
