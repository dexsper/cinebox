//! Local SQLite via SQLx: TMDB cache, playback prefs, watch history, and TorrServer sync state.

mod cache;
mod library;
mod prefs;
mod search;
mod skip;
mod torrserver;
mod types;
mod watch;

use std::io;
use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};

use crate::catalog::{HomeCatalog, HomeRow, HomeRowId};
use crate::paths;

pub use types::{
    CONFIG_TTL, CacheHit, CacheKey, DETAILS_TTL, HOME_FAST_TTL, HOME_SLOW_TTL, KIND_CARD, KIND_CONFIG, KIND_HOME,
    KIND_MEDIA, KIND_PERSON, KIND_SEASON, KIND_SKIP, MAX_AGE, RECENT_RELEASE_LIMIT, RECENT_ROW_LIMIT,
    SEARCH_HISTORY_LIMIT, SEASON_TTL, SKIP_SEGMENTS_TTL, ServerMatch, TorrentPlaybackPrefs, WatchHistoryEntry,
    WatchKey, WatchedTitle, allowed_image_sizes, card_ttl, home_ttl, image_size_key, language_key, media_cache_id,
    media_kind_from_key, media_kind_key, media_ttl, person_cache_id, season_cache_id, unix_now,
};

/// Failures opening or talking to the local database.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("could not determine the data directory")]
    NoDataDir(#[source] io::Error),
    #[error("could not create database directory {}", .path.display())]
    CreateDir {
        path: std::path::PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("sqlite error")]
    Sqlite(#[from] sqlx::Error),
    #[error("migration failed")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("failed to serialize cache payload")]
    Serialize(#[source] serde_json::Error),
    #[error("failed to parse cache payload")]
    Deserialize(#[source] serde_json::Error),
}

/// Local app database (TMDB cache + watch history).
#[derive(Debug)]
pub struct Store {
    pool: SqlitePool,
}

impl Store {
    /// `cinebox.sqlite` in the platform data directory ([`paths::AppDirs`]).
    ///
    /// # Errors
    ///
    /// No data directory for this platform, or sqlite errors.
    pub async fn system() -> Result<Self, StoreError> {
        let dirs = paths::AppDirs::system().map_err(StoreError::NoDataDir)?;

        Self::open(dirs.data.join("cinebox.sqlite")).await
    }

    /// Open (or create) the database at `path` and run embedded migrations.
    ///
    /// An older rusqlite file without `_sqlx_migrations` is deleted and rebuilt.
    ///
    /// # Errors
    ///
    /// Sqlite setup or migration failures. The file is kept, one migrated by a newer version included.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|source| StoreError::CreateDir { path: parent.to_path_buf(), source })?;
        }

        let mut store = connect(path).await?;

        // Before `run`: it creates `_sqlx_migrations` first, in a rusqlite file too.
        if store.is_from_rusqlite().await? {
            store.pool.close().await;
            remove_sqlite_files(path);
            store = connect(path).await?;
        }

        sqlx::migrate!("./migrations").run(&store.pool).await?;

        Ok(store)
    }

    async fn is_from_rusqlite(&self) -> Result<bool, StoreError> {
        let query = sqlx::query_scalar::<_, String>("SELECT name FROM sqlite_master WHERE type = 'table'");
        let tables = query.fetch_all(&self.pool).await?;

        Ok(!tables.is_empty() && !tables.iter().any(|table| table == "_sqlx_migrations"))
    }

    /// In-memory database for tests.
    ///
    /// # Errors
    ///
    /// Sqlite setup failures.
    pub async fn memory() -> Result<Self, StoreError> {
        let opts = SqliteConnectOptions::from_str("sqlite::memory:")?
            .journal_mode(SqliteJournalMode::Wal)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));

        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(opts).await?;

        sqlx::migrate!("./migrations").run(&pool).await?;

        Ok(Self { pool })
    }

    /// Drop TMDB JSON older than six months, then collect unreferenced images.
    ///
    /// # Errors
    ///
    /// Sqlite failures.
    pub async fn maintenance(&self, allowed_sizes: &[String]) -> Result<(), StoreError> {
        self.purge_expired().await?;
        self.gc_images(allowed_sizes).await
    }

    /// Home shelves from disk. `fresh` is true when every remote row is within its TTL.
    ///
    /// # Errors
    ///
    /// Sqlite or JSON parse failures.
    pub async fn home_catalog(&self, language: &str) -> Result<Option<(HomeCatalog, bool)>, StoreError> {
        let mut cached = self.home_rows(language).await?;

        let mut rows = vec![self.recently_watched_row().await?];
        let history_empty = rows[0].items.is_empty();
        rows.push(HomeRow::empty(HomeRowId::Watching));
        rows.push(HomeRow::empty(HomeRowId::Planned));
        let mut any = false;
        let mut fresh = true;

        for id in HomeRowId::REMOTE {
            let Some(hit) = cached.remove(id.as_key()) else {
                fresh = false;
                rows.push(HomeRow::empty(id));
                continue;
            };

            any = true;
            if !hit.is_fresh(home_ttl(id)) {
                fresh = false;
            }
            rows.push(hit.value);
        }

        if !any {
            if history_empty {
                return Ok(None);
            }

            return Ok(Some((HomeCatalog { rows }, false)));
        }

        Ok(Some((HomeCatalog { rows }, fresh)))
    }

    /// All remote home rows for `language` in one `IN` query instead of one
    /// `get_json` round-trip per shelf.
    async fn home_rows(
        &self,
        language: &str,
    ) -> Result<std::collections::HashMap<String, CacheHit<HomeRow>>, StoreError> {
        let placeholders = vec!["?"; HomeRowId::REMOTE.len()].join(", ");
        let sql = format!(
            "SELECT id, fetched_at, payload FROM tmdb_cache \
             WHERE language = ? AND kind = ? AND id IN ({placeholders})"
        );

        // The SQL is built from a fixed template plus `?` placeholders only.
        let sql = sqlx::AssertSqlSafe(sql);
        let mut query = sqlx::query_as::<_, (String, i64, String)>(sql).bind(language).bind(KIND_HOME);
        for id in HomeRowId::REMOTE {
            query = query.bind(id.as_key());
        }

        let rows = query.fetch_all(&self.pool).await?;

        let max_age = i64::try_from(MAX_AGE.as_secs()).unwrap_or(i64::MAX);
        let mut out = std::collections::HashMap::new();

        for (id, fetched_at, payload) in rows {
            if types::age_secs(fetched_at) >= max_age {
                continue;
            }

            let value: HomeRow = serde_json::from_str(&payload).map_err(StoreError::Deserialize)?;

            // Failures were cached by older versions; they are not a loaded row.
            if value.error.is_some() {
                continue;
            }

            out.insert(id, CacheHit { value, fetched_at });
        }

        Ok(out)
    }
}

async fn connect(path: &Path) -> Result<Store, StoreError> {
    let opts = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    let pool = SqlitePoolOptions::new().max_connections(4).connect_with(opts).await?;

    Ok(Store { pool })
}

fn remove_sqlite_files(path: &Path) {
    let path_str = path.to_string_lossy();
    let wal = format!("{path_str}-wal");
    let shm = format!("{path_str}-shm");

    for file in [path, Path::new(&wal), Path::new(&shm)] {
        // Best effort: a file left behind makes the following `connect` fail, and that error is returned.
        drop(std::fs::remove_file(file));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{CatalogItem, HomeRow, HomeRowId};
    use crate::ids::{MediaKind, TmdbId};
    use crate::section::Section;
    use crate::settings::{PosterSize, VideoScale};

    fn sample_item(path: &str) -> CatalogItem {
        CatalogItem {
            id: TmdbId::new(1),
            kind: MediaKind::Movie,
            title: String::from("Dune"),
            year: Some(2021),
            vote: Some(8.0),
            poster_path: Some(String::from(path)),
        }
    }

    fn sample_row(path: &str) -> HomeRow {
        HomeRow { id: HomeRowId::NowPlaying, items: vec![sample_item(path)], error: None }
    }

    fn sizes() -> Vec<String> {
        allowed_image_sizes(PosterSize::W500)
    }

    fn history_entry(id: u32, title: &str) -> WatchHistoryEntry {
        WatchHistoryEntry {
            kind: MediaKind::Movie,
            id: TmdbId::new(id),
            section: Section::Movies,
            title: title.to_owned(),
            poster_path: Some(String::from("/p.jpg")),
            year: Some(2021),
            vote: Some(8.0),
            season: None,
            episode: None,
            episode_title: None,
            time: 12.0,
            duration: 7200.0,
        }
    }

    /// A database path in a folder of its own, empty at the start.
    fn database_path(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("cinebox-db-test-{name}"));
        drop(std::fs::remove_dir_all(&folder));

        folder.join("cinebox.sqlite")
    }

    #[tokio::test]
    async fn a_database_from_a_newer_version_is_kept() -> Result<(), StoreError> {
        let path = database_path("newer");
        let store = Store::open(&path).await?;
        store.upsert_watch_history(&history_entry(1, "Kept"), None).await?;
        sqlx::query("UPDATE _sqlx_migrations SET version = 999 WHERE version = 5").execute(&store.pool).await?;
        store.pool.close().await;

        let refused = Store::open(&path).await;
        assert!(matches!(refused, Err(StoreError::Migrate(_))));

        let kept = connect(&path).await?;
        assert_eq!(kept.recently_watched(10, None).await?[0].title, "Kept");

        Ok(())
    }

    #[tokio::test]
    async fn a_rusqlite_database_is_rebuilt() -> Result<(), StoreError> {
        let path = database_path("rusqlite");
        Store::open(&path).await?.pool.close().await;

        let legacy = connect(&path).await?;
        sqlx::query("DROP TABLE _sqlx_migrations").execute(&legacy.pool).await?;
        legacy.upsert_watch_history(&history_entry(1, "Old"), None).await?;
        legacy.pool.close().await;

        let rebuilt = Store::open(&path).await?;
        assert_eq!(rebuilt.recently_watched(10, None).await?, Vec::new());

        Ok(())
    }

    #[tokio::test]
    async fn json_roundtrip_is_language_scoped() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        let row = sample_row("/a.jpg");

        store
            .put_json(CacheKey { language: "en-US", kind: KIND_HOME, id: row.id.as_key() }, &row, &row.image_paths())
            .await?;

        let key = CacheKey { language: "en-US", kind: KIND_HOME, id: row.id.as_key() };
        let got = store.get_json::<HomeRow>(key).await?;
        assert!(got.is_some());

        if let Some(hit) = got {
            assert_eq!(hit.value.items[0].title, "Dune");
        }

        assert!(
            store
                .get_json::<HomeRow>(CacheKey { language: "ru-RU", kind: KIND_HOME, id: row.id.as_key() })
                .await?
                .is_none()
        );

        Ok(())
    }

    #[tokio::test]
    async fn expired_json_is_hidden() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        let row = sample_row("/a.jpg");
        let old = unix_now() - i64::try_from(MAX_AGE.as_secs()).unwrap_or(0) - 10;

        store
            .put_json_at(CacheKey { language: "", kind: KIND_HOME, id: row.id.as_key() }, &row, &row.image_paths(), old)
            .await?;

        assert!(
            store.get_json::<HomeRow>(CacheKey { language: "", kind: KIND_HOME, id: row.id.as_key() }).await?.is_none()
        );

        Ok(())
    }

    #[tokio::test]
    async fn unreferenced_image_is_collected() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        store.put_image("w500", "/old.jpg", b"old").await?;
        store.put_image("w500", "/new.jpg", b"new").await?;
        store.set_image_accessed_at("/old.jpg", 1).await?;

        let row = sample_row("/new.jpg");
        store
            .put_json(CacheKey { language: "", kind: KIND_HOME, id: row.id.as_key() }, &row, &row.image_paths())
            .await?;

        store.gc_images(&sizes()).await?;

        assert!(store.get_image("w500", "/old.jpg").await?.is_none());
        assert_eq!(store.get_image("w500", "/new.jpg").await?, Some(b"new".to_vec()));

        Ok(())
    }

    #[tokio::test]
    async fn home_catalog_reports_freshness() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        assert!(store.home_catalog("").await?.is_none());

        for id in HomeRowId::REMOTE {
            let row = HomeRow { id, items: vec![sample_item("/a.jpg")], error: None };
            store
                .put_json(CacheKey { language: "", kind: KIND_HOME, id: id.as_key() }, &row, &row.image_paths())
                .await?;
        }

        let got = store.home_catalog("").await?;
        assert!(got.is_some());

        if let Some((catalog, fresh)) = got {
            assert!(fresh);
            assert_eq!(catalog.rows.len(), HomeRowId::ALL.len());
        }

        Ok(())
    }

    #[tokio::test]
    async fn a_cached_failure_is_not_a_fresh_row() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        for id in HomeRowId::REMOTE {
            let row = HomeRow { id, items: Vec::new(), error: Some(String::from("connect timed out")) };
            store.put_json(CacheKey { language: "", kind: KIND_HOME, id: id.as_key() }, &row, &[]).await?;
        }

        let got = store.home_catalog("").await?;
        let fresh = got.is_some_and(|(_, fresh)| fresh);
        assert!(!fresh, "failed rows must be fetched again");

        Ok(())
    }

    #[tokio::test]
    async fn torrent_prefs_roundtrip() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        assert!(store.get_torrent_prefs("deadbeef").await?.is_none());

        let prefs = TorrentPlaybackPrefs { scale: VideoScale::Zoom130, speed: 1.5, aid: 2, sid: 0 };
        store.put_torrent_prefs("deadbeef", &prefs).await?;

        assert_eq!(store.get_torrent_prefs("deadbeef").await?, Some(prefs));
        assert!(store.get_torrent_prefs("cafebabe").await?.is_none());

        let updated = TorrentPlaybackPrefs { speed: 2.0, ..prefs };
        store.put_torrent_prefs("deadbeef", &updated).await?;

        assert_eq!(store.get_torrent_prefs("deadbeef").await?, Some(updated));
        Ok(())
    }

    #[tokio::test]
    async fn clear_tmdb_keeps_torrent_prefs() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        let prefs = TorrentPlaybackPrefs::default();

        store.put_torrent_prefs("deadbeef", &prefs).await?;
        store.clear_tmdb().await?;

        assert_eq!(store.get_torrent_prefs("deadbeef").await?, Some(prefs));
        Ok(())
    }

    #[test]
    fn media_cache_id_is_stable() {
        assert_eq!(media_cache_id(MediaKind::Movie, TmdbId::new(550)), "movie:550");

        assert_eq!(season_cache_id(TmdbId::new(10), 2), "10:2");
    }

    #[tokio::test]
    async fn watch_timeline_roundtrip() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        let episode = WatchKey { kind: MediaKind::Tv, id: TmdbId::new(10), season: Some(1), episode: Some(2) };
        let next_episode = WatchKey { episode: Some(3), ..episode };
        let movie = WatchKey { kind: MediaKind::Movie, id: TmdbId::new(7), season: None, episode: None };

        assert!(store.get_watch_timeline(episode).await?.is_none());

        store.upsert_watch_timeline(episode, 15.5, 2400.0).await?;

        assert_eq!(store.get_watch_timeline(episode).await?, Some((15.5, 2400.0)));
        assert!(store.get_watch_timeline(next_episode).await?.is_none());

        store.upsert_watch_timeline(movie, 90.0, 7200.0).await?;

        assert_eq!(store.get_watch_timeline(movie).await?, Some((90.0, 7200.0)));

        Ok(())
    }

    #[tokio::test]
    async fn recently_watched_is_mru_and_one_per_media() -> Result<(), StoreError> {
        let store = Store::memory().await?;

        store.upsert_watch_history(&history_entry(1, "First"), Some("deadbeef")).await?;
        store.upsert_watch_history(&history_entry(2, "Second"), None).await?;
        store.upsert_watch_history(&history_entry(1, "First again"), Some("deadbeef")).await?;

        let recent = store.recently_watched(20, None).await?;
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].id, TmdbId::new(1));
        assert_eq!(recent[0].title, "First again");
        assert_eq!(recent[1].id, TmdbId::new(2));

        let keys = store.watched_keys().await?;
        assert_eq!(keys.len(), 2);

        assert_eq!(store.watch_release_hashes(MediaKind::Movie, TmdbId::new(1)).await?, vec![String::from("deadbeef")]);

        let row = store.recently_watched_row().await?;
        assert_eq!(row.id, HomeRowId::RecentlyWatched);
        assert_eq!(row.items.len(), 2);

        Ok(())
    }

    #[tokio::test]
    async fn recently_watched_filters_by_section() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        let anime = WatchHistoryEntry { kind: MediaKind::Tv, section: Section::Anime, ..history_entry(2, "Anime") };

        store.upsert_watch_history(&history_entry(1, "Movie"), None).await?;
        store.upsert_watch_history(&anime, None).await?;

        let recent = store.recently_watched(20, Some(Section::Anime)).await?;
        let ids: Vec<TmdbId> = recent.iter().map(|item| item.id).collect();
        assert_eq!(ids, vec![TmdbId::new(2)]);

        Ok(())
    }

    #[tokio::test]
    async fn legacy_history_rows_fall_back_to_kind_section() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        let show = WatchHistoryEntry { kind: MediaKind::Tv, section: Section::Tv, ..history_entry(3, "Show") };
        store.upsert_watch_history(&show, None).await?;
        sqlx::query("UPDATE watch_history SET section = NULL").execute(&store.pool).await?;

        let recent = store.recently_watched(20, Some(Section::Tv)).await?;
        assert_eq!(recent.len(), 1);

        Ok(())
    }

    #[tokio::test]
    async fn an_import_never_overwrites_newer_local_history() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        store.upsert_watch_history(&history_entry(1, "Local"), Some("local")).await?;

        let server = WatchHistoryEntry { time: 30.0, ..history_entry(1, "Server") };
        let written = store.import_watch_history(&server, "server", 1).await?;

        assert!(!written);
        assert_eq!(store.recently_watched(10, None).await?[0].title, "Local");
        assert_eq!(store.watch_release_hashes(MediaKind::Movie, TmdbId::new(1)).await?, vec![String::from("local")]);

        Ok(())
    }

    #[tokio::test]
    async fn a_newer_import_moves_the_title_up() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        store.upsert_watch_history(&history_entry(1, "Watched here"), None).await?;
        store.upsert_watch_history(&history_entry(2, "Older"), None).await?;

        let server = WatchHistoryEntry { time: 30.0, ..history_entry(1, "Watched there") };
        let written = store.import_watch_history(&server, "aa", unix_now() + 60).await?;

        let recent = store.recently_watched(10, None).await?;
        assert!(written);
        assert_eq!(recent[0].title, "Watched there");
        assert_eq!(store.watch_release_hashes(MediaKind::Movie, TmdbId::new(1)).await?, vec![String::from("aa")]);

        Ok(())
    }

    #[tokio::test]
    async fn a_watched_title_has_the_time_it_was_watched() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        store.import_watch_history(&history_entry(1, "Watched there"), "aa", 200).await?;

        let watched = store.watched_titles(10, None).await?;

        assert_eq!(watched[0].item.id, TmdbId::new(1));
        assert_eq!(watched[0].updated_at, 200);

        Ok(())
    }

    #[tokio::test]
    async fn an_unstarted_import_keeps_the_local_position_and_badge() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        store.upsert_watch_history(&history_entry(1, "Started"), None).await?;

        let added = WatchHistoryEntry { time: 0.0, duration: 0.0, ..history_entry(1, "Added elsewhere") };
        store.import_watch_history(&added, "aa", unix_now() + 60).await?;
        let never_started = WatchHistoryEntry { time: 0.0, ..history_entry(2, "Never started") };
        store.import_watch_history(&never_started, "bb", 1).await?;

        let keys = store.watched_keys().await?;
        assert_eq!(store.recently_watched(10, None).await?.len(), 2);
        assert_eq!(keys, vec![(MediaKind::Movie, TmdbId::new(1))]);

        Ok(())
    }

    #[tokio::test]
    async fn a_title_noted_without_a_position_keeps_all_but_its_time() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        let episode = WatchHistoryEntry {
            kind: MediaKind::Tv,
            season: Some(1),
            episode: Some(2),
            episode_title: Some(String::from("The Kingsroad")),
            ..history_entry(1, "Show")
        };
        store.upsert_watch_history(&episode, None).await?;
        sqlx::query("UPDATE watch_history SET updated_at = 100").execute(&store.pool).await?;

        let live = WatchHistoryEntry { season: Some(3), episode: Some(4), title: String::from("Live"), ..episode };
        store.note_watched(&live).await?;

        let columns = "SELECT title, season, episode, episode_title, time, duration FROM watch_history";
        let kept: (String, u32, u32, String, f64, f64) = sqlx::query_as(columns).fetch_one(&store.pool).await?;
        let watched = store.watched_titles(10, None).await?;
        assert_eq!(kept, (String::from("Show"), 1, 2, String::from("The Kingsroad"), 12.0, 7200.0));
        assert!(watched[0].updated_at > 100);

        Ok(())
    }

    #[tokio::test]
    async fn a_title_noted_without_a_position_is_on_top_and_has_no_badge() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        store.note_watched(&history_entry(1, "Channel")).await?;
        store.upsert_watch_history(&history_entry(2, "Film"), None).await?;

        // All in the same second, most of the time.
        store.note_watched(&history_entry(1, "Channel")).await?;

        let ids: Vec<TmdbId> = store.recently_watched(10, None).await?.iter().map(|item| item.id).collect();
        assert_eq!(ids, [TmdbId::new(1), TmdbId::new(2)]);
        assert_eq!(store.watched_keys().await?, [(MediaKind::Movie, TmdbId::new(2))]);

        Ok(())
    }

    #[tokio::test]
    async fn an_imported_position_keeps_the_known_duration() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        let movie = WatchKey { kind: MediaKind::Movie, id: TmdbId::new(7), season: None, episode: None };
        store.upsert_watch_timeline(movie, 90.0, 7200.0).await?;

        store.import_watch_timeline(movie, 1800.0).await?;

        assert_eq!(store.get_watch_timeline(movie).await?, Some((1800.0, 7200.0)));

        Ok(())
    }

    #[tokio::test]
    async fn watch_release_keeps_three_newest_hashes() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        let id = TmdbId::new(1);

        store.upsert_watch_history(&history_entry(1, "A"), Some("hash1")).await?;
        store.upsert_watch_history(&history_entry(1, "A"), Some("hash2")).await?;
        store.upsert_watch_history(&history_entry(1, "A"), Some("hash3")).await?;
        store.upsert_watch_history(&history_entry(1, "A"), Some("hash4")).await?;

        let hashes = store.watch_release_hashes(MediaKind::Movie, id).await?;
        assert_eq!(hashes, vec![String::from("hash4"), String::from("hash3"), String::from("hash2")]);

        Ok(())
    }

    #[tokio::test]
    async fn clear_tmdb_keeps_watch_history() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        store.upsert_watch_history(&history_entry(9, "Kept"), None).await?;
        store.clear_tmdb().await?;

        let recent = store.recently_watched(10, None).await?;
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].id, TmdbId::new(9));

        Ok(())
    }

    #[tokio::test]
    async fn search_history_is_mru_capped_and_case_insensitive() -> Result<(), StoreError> {
        let store = Store::memory().await?;

        store.record_search("   ").await?;
        assert_eq!(store.recent_searches(10).await?, Vec::<String>::new());

        store.record_search("Dune").await?;
        store.record_search("Alien").await?;
        store.record_search("dune").await?;

        let recent = store.recent_searches(10).await?;
        assert_eq!(recent, vec![String::from("dune"), String::from("Alien")]);

        for index in 0..SEARCH_HISTORY_LIMIT + 2 {
            let query = format!("q{index}");
            store.record_search(&query).await?;
        }

        let kept = store.recent_searches(20).await?;
        assert_eq!(kept.len(), SEARCH_HISTORY_LIMIT);
        assert_eq!(kept[0], format!("q{}", SEARCH_HISTORY_LIMIT + 1));
        assert!(!kept.iter().any(|query| query == "dune"));

        Ok(())
    }

    #[tokio::test]
    async fn clear_tmdb_keeps_search_history() -> Result<(), StoreError> {
        let store = Store::memory().await?;
        store.record_search("Dune").await?;
        store.clear_tmdb().await?;

        let recent = store.recent_searches(10).await?;
        assert_eq!(recent, vec![String::from("Dune")]);

        Ok(())
    }
}
