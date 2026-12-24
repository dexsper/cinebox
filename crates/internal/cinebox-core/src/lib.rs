//! Shared models and settings persistence.

#![forbid(unsafe_code)]

pub mod catalog;
pub mod db;
pub mod http;
pub mod ids;
pub mod library;
pub mod media;
pub mod paths;
pub mod presets;
pub mod section;
pub mod settings;

pub use catalog::{
    CatalogItem, HomeCatalog, HomeRow, HomeRowId, normalize_tmdb_path, parse_tmdb_image_url, poster_paths,
    rehost_image_url, tmdb_image_url, tmdb_image_url_pieces, tmdb_path_of_link, year_from_date,
};
pub use cinebox_typograf::{decode_entities, typograph};
pub use db::{
    CONFIG_TTL, CacheHit, CacheKey, DETAILS_TTL, HOME_SLOW_TTL, KIND_CARD, KIND_CONFIG, KIND_HOME, KIND_MEDIA,
    KIND_PERSON, KIND_SEASON, KIND_SKIP, RECENT_ROW_LIMIT, SEARCH_HISTORY_LIMIT, SEASON_TTL, SKIP_SEGMENTS_TTL,
    ServerMatch, Store, StoreError, TorrentPlaybackPrefs, WatchHistoryEntry, WatchKey, WatchedTitle,
    allowed_image_sizes, card_ttl, home_ttl, image_size_key, language_key, media_cache_id, media_kind_from_key,
    media_kind_key, media_ttl, person_cache_id, season_cache_id, unix_now,
};
pub use http::{BaseUrlError, join_url, normalize_base_url};
pub use ids::{MediaKind, TmdbId};
pub use library::{LibraryEntry, LibraryList, LibraryMark, ListStatus};
pub use media::{CreditPerson, MediaDetails, PersonDetails, Trailer, decode_certification, format_money};
pub use paths::AppDirs;
pub use presets::{ParserPreset, ServicePresets, TmdbPreset, TorrPresets};
pub use section::Section;
pub use settings::{
    DecodingMode, GeneralSettings, Overscan, ParserKind, ParserSettings, PlayerSettings, PosterSize, QualityBand,
    SecretString, Settings, SettingsError, SettingsStore, SkipSegmentsSettings, TorrServerSettings, UiLanguage,
    VideoScale,
};
