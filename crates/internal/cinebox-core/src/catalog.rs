//! Home catalog rows and tiles.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::ids::{MediaKind, TmdbId};
use crate::settings::PosterSize;

const IMAGE_BASE: &str = "https://image.tmdb.org/t/p";

/// Build a TMDB image URL from a `poster_path` / `profile_path` / `backdrop_path`.
#[must_use]
pub fn tmdb_image_url(path: Option<&str>, size: &str) -> Option<String> {
    let pieces = tmdb_image_url_pieces(path, size)?;

    Some(pieces.concat())
}

/// [`tmdb_image_url`] in pieces, for a caller that needs the same one again and again and has memory to join them in.
#[must_use]
pub fn tmdb_image_url_pieces<'a>(path: Option<&'a str>, size: &'a str) -> Option<[&'a str; 5]> {
    let path = bare_path(path)?;

    Some([IMAGE_BASE, "/", size, "/", path])
}

/// Canonical TMDB file path (`/abc.jpg`), or `None` if empty.
#[must_use]
pub fn normalize_tmdb_path(path: Option<&str>) -> Option<String> {
    let path = bare_path(path)?;

    Some(format!("/{path}"))
}

fn bare_path(path: Option<&str>) -> Option<&str> {
    let path = path?.trim();
    if path.is_empty() {
        return None;
    }

    Some(path.trim_start_matches('/'))
}

/// Split `https://image.tmdb.org/t/p/{size}/{path}` into size token and canonical path.
#[must_use]
pub fn parse_tmdb_image_url(url: &str) -> Option<(String, String)> {
    let (size, path) = split_size(url.strip_prefix(IMAGE_BASE)?)?;

    Some((size.to_owned(), path.to_owned()))
}

/// Canonical path (`/abc.jpg`) of the TMDB image that `link` leads to, whatever its size. A link without encryption
/// counts too, as old ones often are. What comes after `?` or `#` is left out: it changes nothing about the image, and
/// it may be a secret.
#[must_use]
pub fn tmdb_path_of_link(link: &str) -> Option<&str> {
    let address = without_scheme(link)?.split(['?', '#']).next()?;
    let (_, path) = split_size(address.strip_prefix(without_scheme(IMAGE_BASE)?)?)?;

    // TMDB has no folders below the size.
    let is_file = path.rfind('/') == Some(0);

    is_file.then_some(path)
}

fn without_scheme(link: &str) -> Option<&str> {
    link.strip_prefix("https://").or_else(|| link.strip_prefix("http://"))
}

/// The size and the path of `/{size}/{path}`. The path keeps its slash.
fn split_size(rest: &str) -> Option<(&str, &str)> {
    let rest = rest.strip_prefix('/')?;
    let (size, path) = rest.split_at(rest.find('/')?);
    if size.is_empty() || path == "/" {
        return None;
    }

    Some((size, path))
}

/// Point a canonical `https://image.tmdb.org/t/p/...` URL at `base` (such as `https://proxy.example/t/p`).
///
/// An empty `base` or a URL that is not a canonical TMDB image comes back unchanged.
#[must_use]
pub fn rehost_image_url<'a>(url: &'a str, base: &str) -> Cow<'a, str> {
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() {
        return Cow::Borrowed(url);
    }

    let Some(rest) = url.strip_prefix(IMAGE_BASE) else { return Cow::Borrowed(url) };
    let Some(rest) = rest.strip_prefix('/') else { return Cow::Borrowed(url) };

    Cow::Owned(format!("{base}/{rest}"))
}

/// A home-screen shelf.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeRowId {
    RecentlyWatched,
    Watching,
    Planned,
    NowPlaying,
    TrendingDay,
    TrendingWeek,
    PopularMovies,
    PopularTv,
    TopRatedMovies,
    TopRatedTv,
}

impl HomeRowId {
    pub const ALL: [Self; 10] = [
        Self::RecentlyWatched,
        Self::Watching,
        Self::Planned,
        Self::NowPlaying,
        Self::TrendingDay,
        Self::TrendingWeek,
        Self::PopularMovies,
        Self::PopularTv,
        Self::TopRatedMovies,
        Self::TopRatedTv,
    ];

    /// Rows read from the local database.
    pub const LOCAL: [Self; 3] = [Self::RecentlyWatched, Self::Watching, Self::Planned];

    /// Rows fetched from TMDB (not local history).
    pub const REMOTE: [Self; 7] = [
        Self::NowPlaying,
        Self::TrendingDay,
        Self::TrendingWeek,
        Self::PopularMovies,
        Self::PopularTv,
        Self::TopRatedMovies,
        Self::TopRatedTv,
    ];

    /// Stable cache key for this shelf.
    #[must_use]
    pub const fn as_key(self) -> &'static str {
        match self {
            Self::RecentlyWatched => "recently_watched",
            Self::Watching => "watching",
            Self::Planned => "planned",
            Self::NowPlaying => "now_playing",
            Self::TrendingDay => "trending_day",
            Self::TrendingWeek => "trending_week",
            Self::PopularMovies => "popular_movies",
            Self::PopularTv => "popular_tv",
            Self::TopRatedMovies => "top_rated_movies",
            Self::TopRatedTv => "top_rated_tv",
        }
    }

    /// TMDB list rows that can load extra pages. Local rows cannot.
    #[must_use]
    pub const fn is_remote(self) -> bool {
        !matches!(self, Self::RecentlyWatched | Self::Watching | Self::Planned)
    }
}

/// One movie/TV tile on the home screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogItem {
    pub id: TmdbId,
    pub kind: MediaKind,
    pub title: String,
    pub year: Option<u16>,
    pub vote: Option<f32>,
    pub poster_path: Option<String>,
}

impl CatalogItem {
    /// Full TMDB image URL, or `None` if there is no poster.
    #[must_use]
    pub fn poster_url(&self, size: PosterSize) -> Option<String> {
        tmdb_image_url(self.poster_path.as_deref(), size.tmdb_path())
    }
}

/// Parse `YYYY-MM-DD` (or any string starting with a year) into a year.
#[must_use]
pub fn year_from_date(date: &str) -> Option<u16> {
    date.get(..4)?.parse().ok()
}

/// One home shelf: items and/or a row-level error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HomeRow {
    pub id: HomeRowId,
    pub items: Vec<CatalogItem>,
    pub error: Option<String>,
}

impl HomeRow {
    #[must_use]
    pub fn empty(id: HomeRowId) -> Self {
        Self { id, items: Vec::new(), error: None }
    }

    /// Poster paths on this shelf.
    #[must_use]
    pub fn image_paths(&self) -> Vec<String> {
        poster_paths(&self.items)
    }
}

/// Distinct canonical poster paths of `items`, for image-cache references.
#[must_use]
pub fn poster_paths(items: &[CatalogItem]) -> Vec<String> {
    let mut paths = Vec::new();
    for item in items {
        let Some(path) = normalize_tmdb_path(item.poster_path.as_deref()) else {
            continue;
        };

        if paths.contains(&path) {
            continue;
        }

        paths.push(path);
    }
    paths
}

/// Full home payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HomeCatalog {
    pub rows: Vec<HomeRow>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poster_url_uses_size_and_strips_slash() {
        let item = CatalogItem {
            id: TmdbId::new(1),
            kind: MediaKind::Movie,
            title: String::from("Test"),
            year: Some(2024),
            vote: Some(8.1),
            poster_path: Some(String::from("/abc.jpg")),
        };

        assert_eq!(item.poster_url(PosterSize::W342).as_deref(), Some("https://image.tmdb.org/t/p/w342/abc.jpg"));

        assert_eq!(
            parse_tmdb_image_url("https://image.tmdb.org/t/p/w500/abc.jpg"),
            Some((String::from("w500"), String::from("/abc.jpg")))
        );
    }

    #[test]
    fn a_link_to_an_image_of_tmdb_gives_its_path() {
        for link in ["https://image.tmdb.org/t/p/original/a.jpg", "http://image.tmdb.org/t/p/w185/a.jpg"] {
            assert_eq!(tmdb_path_of_link(link), Some("/a.jpg"), "{link}");
        }

        for link in ["https://img.test/t/p/w185/a.jpg", "https://image.tmdb.org/t/p/w185/", "/a.jpg"] {
            assert_eq!(tmdb_path_of_link(link), None, "{link}");
        }
    }

    #[test]
    fn only_the_file_of_a_link_to_tmdb_is_its_path() {
        for link in ["https://image.tmdb.org/t/p/w500/a.jpg?token=abc#x", "https://image.tmdb.org/t/p/w500/a.jpg#x?y"] {
            assert_eq!(tmdb_path_of_link(link), Some("/a.jpg"), "{link}");
        }

        for link in ["https://image.tmdb.org/t/p/w500/a.jpg/b", "https://image.tmdb.org/t/p/w500/?a.jpg"] {
            assert_eq!(tmdb_path_of_link(link), None, "{link}");
        }
    }

    #[test]
    fn year_parses_iso_date() {
        assert_eq!(year_from_date("2024-12-01"), Some(2024));
        assert_eq!(year_from_date(""), None);
    }
}
