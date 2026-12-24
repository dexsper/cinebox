//! `plugins.sqlite`: what plugins keep for themselves, and what the user keeps of them: cards, their pictures and what
//! was watched.

mod cards;
mod pictures;

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions, SqliteSynchronous};

use crate::MEBIBYTE;
use crate::manifest::PluginId;
use crate::registry::{FileKey, Position, ReleaseKey};
use cards::strip_cards;

pub(crate) use pictures::{CachedPicture, PictureKey};

const QUOTA_BYTES: usize = 5 * MEBIBYTE;
const ENTRY_OVERHEAD_BYTES: usize = 64;
const MAX_CONNECTIONS: u32 = 2;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    #[error("cannot use the database of plugins")]
    Sqlite(#[from] sqlx::Error),

    #[error("cannot update the database of plugins")]
    Migrate(#[from] sqlx::migrate::MigrateError),

    #[error("the plugin has used its {} MB of storage", QUOTA_BYTES / MEBIBYTE)]
    Full,

    /// It has a place in the lists and the history of the app itself.
    #[error("the card is a title of TMDB and not of the plugin")]
    TmdbCard,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceId {
    pub plugin: PluginId,

    /// Id of the source inside the plugin.
    pub source: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Store {
    pool: SqlitePool,

    /// One connection for the pictures alone. A screen full of them takes its time, and nothing else has to stand in
    /// that line.
    pictures: SqlitePool,

    /// One connection to read the history with, because the first page of the app shows it. The others may all be taken
    /// by writes that wait for the disk.
    history: SqlitePool,
}

impl Store {
    /// Open or create the database at `path`. The file is kept whatever goes wrong, one from a newer version included.
    pub(crate) async fn open(path: &Path) -> Result<Self, StoreError> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(BUSY_TIMEOUT)
            // Otherwise deleted text stays readable in the free space of the file.
            .pragma("secure_delete", "ON");

        // Whoever waits for a picture need not wait until it is safe from a power cut: it can be downloaded again.
        let options_of_pictures = options.clone().synchronous(SqliteSynchronous::Normal);

        let pool = SqlitePoolOptions::new().max_connections(MAX_CONNECTIONS).connect_with(options.clone()).await?;
        let pictures = SqlitePoolOptions::new().max_connections(1).connect_lazy_with(options_of_pictures);
        let history = SqlitePoolOptions::new().max_connections(1).connect_lazy_with(options);

        Self { pool, pictures, history }.migrated().await
    }

    #[cfg(test)]
    pub(crate) async fn memory() -> Self {
        let options = SqliteConnectOptions::new().in_memory(true);

        // Every connection has a memory of its own.
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await.unwrap();

        Self { pictures: pool.clone(), history: pool.clone(), pool }.migrated().await.unwrap()
    }

    async fn migrated(self) -> Result<Self, StoreError> {
        sqlx::migrate!("./migrations").run(&self.pool).await?;

        Ok(self)
    }

    /// The JSON stored under `key`.
    pub(crate) async fn get(&self, plugin: &PluginId, key: &str) -> Result<Option<String>, StoreError> {
        let query = sqlx::query_scalar("SELECT value FROM storage WHERE plugin = ? AND key = ?");

        Ok(query.bind(plugin.as_str()).bind(key).fetch_optional(&self.pool).await?)
    }

    /// # Errors
    ///
    /// [`StoreError::Full`] when the plugin would go over its quota; the old value stays then.
    pub(crate) async fn set(&self, plugin: &PluginId, key: &str, value: &str) -> Result<(), StoreError> {
        // The overhead keeps many tiny entries from growing the file past the quota.
        let size_bytes = key.len() + value.len() + ENTRY_OVERHEAD_BYTES;

        // One statement, so two writes at once cannot both take the last free bytes.
        let query = sqlx::query(
            "INSERT INTO storage (plugin, key, value, size) \
             SELECT ?1, ?2, ?3, ?4 \
             WHERE ?4 + (SELECT COALESCE(SUM(size), 0) FROM storage WHERE plugin = ?1 AND key <> ?2) <= ?5 \
             ON CONFLICT (plugin, key) DO UPDATE SET value = excluded.value, size = excluded.size",
        );

        let query = query.bind(plugin.as_str()).bind(key).bind(value).bind(as_integer(size_bytes));
        let done = query.bind(as_integer(QUOTA_BYTES)).execute(&self.pool).await?;

        if done.rows_affected() == 0 { Err(StoreError::Full) } else { Ok(()) }
    }

    pub(crate) async fn remove(&self, plugin: &PluginId, key: &str) -> Result<(), StoreError> {
        let query = sqlx::query("DELETE FROM storage WHERE plugin = ? AND key = ?");
        query.bind(plugin.as_str()).bind(key).execute(&self.pool).await?;

        Ok(())
    }

    pub(crate) async fn keys(&self, plugin: &PluginId) -> Result<Vec<String>, StoreError> {
        let query = sqlx::query_scalar("SELECT key FROM storage WHERE plugin = ? ORDER BY key");

        Ok(query.bind(plugin.as_str()).fetch_all(&self.pool).await?)
    }

    /// Erase everything about `plugin` but what the user keeps, from the files too. The cards lose their `play` and the
    /// links of their posters.
    pub(crate) async fn forget(&self, plugin: &PluginId) -> Result<(), StoreError> {
        let mut transaction = self.pool.begin().await?;

        for statement in ["DELETE FROM storage WHERE plugin = ?", "DELETE FROM last_source WHERE plugin = ?"] {
            sqlx::query(statement).bind(plugin.as_str()).execute(&mut *transaction).await?;
        }

        strip_cards(&mut transaction, plugin).await?;
        transaction.commit().await?;

        // The log still holds the pages from before.
        let checkpoint = sqlx::query_scalar("PRAGMA wal_checkpoint(TRUNCATE)");
        let is_busy: bool = checkpoint.fetch_one(&self.pool).await?;

        if is_busy {
            tracing::warn!(%plugin, "the database is busy, what the plugin stored leaves the disk later");
        }

        Ok(())
    }

    /// The source `title` was last played from. `title` is any text that names it for good.
    pub(crate) async fn last_source(&self, title: &str) -> Result<Option<SourceId>, StoreError> {
        let query = sqlx::query_as::<_, (String, String)>("SELECT plugin, source FROM last_source WHERE title = ?");
        let found = query.bind(title).fetch_optional(&self.pool).await?;

        Ok(found.and_then(|(plugin, source)| Some(SourceId { plugin: PluginId::parse(&plugin)?, source })))
    }

    pub(crate) async fn set_last_source(&self, title: &str, last: &SourceId) -> Result<(), StoreError> {
        let query = sqlx::query(
            "INSERT INTO last_source (title, plugin, source) VALUES (?, ?, ?) \
             ON CONFLICT (title) DO UPDATE SET plugin = excluded.plugin, source = excluded.source",
        );

        query.bind(title).bind(last.plugin.as_str()).bind(&last.source).execute(&self.pool).await?;

        Ok(())
    }

    pub(crate) async fn forget_last_source(&self, title: &str) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM last_source WHERE title = ?").bind(title).execute(&self.pool).await?;

        Ok(())
    }

    /// Where the files of `card` were left, by the id of the file.
    pub(crate) async fn positions(
        &self,
        source: &SourceId,
        card: &str,
    ) -> Result<HashMap<String, Position>, StoreError> {
        let query = sqlx::query_as::<_, (String, f64, f64)>(
            "SELECT file, time, duration FROM file_position WHERE plugin = ? AND source = ? AND card = ?",
        );

        let query = query.bind(source.plugin.as_str()).bind(&source.source).bind(card);
        let rows = query.fetch_all(&self.pool).await?;
        let mut positions = HashMap::with_capacity(rows.len());

        for (file, time, duration) in rows {
            let position = Position { time: to_duration(time), duration: to_duration(duration) };
            positions.insert(file, position);
        }

        Ok(positions)
    }

    pub(crate) async fn set_position(&self, key: &FileKey, position: Position) -> Result<(), StoreError> {
        let query = sqlx::query(
            "INSERT OR REPLACE INTO file_position (plugin, source, card, file, time, duration, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, unixepoch())",
        );

        let SourceId { plugin, source } = &key.source;
        let query = query.bind(plugin.as_str()).bind(source).bind(&key.card).bind(&key.file);
        let query = query.bind(position.time.as_secs_f64()).bind(position.duration.as_secs_f64());
        query.execute(&self.pool).await?;

        Ok(())
    }

    /// The JSON text given to [`Self::set_playback_prefs`].
    pub(crate) async fn playback_prefs(&self, key: &ReleaseKey) -> Result<Option<String>, StoreError> {
        let sql = "SELECT payload FROM playback_prefs WHERE plugin = ? AND source = ? AND card = ? AND release = ?";
        let SourceId { plugin, source } = &key.source;
        let query = sqlx::query_scalar(sql).bind(plugin.as_str()).bind(source).bind(&key.card).bind(&key.release);

        Ok(query.fetch_optional(&self.pool).await?)
    }

    pub(crate) async fn set_playback_prefs(&self, key: &ReleaseKey, prefs: &str) -> Result<(), StoreError> {
        let query = sqlx::query(
            "INSERT OR REPLACE INTO playback_prefs (plugin, source, card, release, payload, updated_at) \
             VALUES (?, ?, ?, ?, ?, unixepoch())",
        );

        let SourceId { plugin, source } = &key.source;
        let query = query.bind(plugin.as_str()).bind(source).bind(&key.card).bind(&key.release);
        query.bind(prefs).execute(&self.pool).await?;

        Ok(())
    }
}

fn as_integer(bytes: usize) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

fn to_duration(seconds: f64) -> Duration {
    // Only a damaged database holds a number that is no duration.
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use sqlx::migrate::Migrator;

    use super::*;
    use crate::test_folder::TestFolder;

    const CARD: &str = "tv:1";
    const DURATION: Duration = Duration::from_mins(25);
    const POSITION: Position = Position { time: Duration::from_millis(700_500), duration: DURATION };

    fn id(text: &str) -> PluginId {
        PluginId::parse(text).unwrap()
    }

    fn source(plugin: &str, source: &str) -> SourceId {
        SourceId { plugin: id(plugin), source: source.to_owned() }
    }

    fn file_key(file: &str) -> FileKey {
        FileKey { source: source("a.a", "web"), card: CARD.to_owned(), file: file.to_owned() }
    }

    fn release_key(release: &str) -> ReleaseKey {
        ReleaseKey { source: source("a.a", "web"), card: CARD.to_owned(), release: release.to_owned() }
    }

    #[tokio::test]
    async fn a_file_that_is_no_database_stays_as_it_is() {
        let folder = TestFolder::new("no-database");
        let path = folder.path().join("plugins.sqlite");
        let contents = "this is not a database, but it may be all that is left of one";
        fs::write(&path, contents).unwrap();

        assert!(matches!(Store::open(&path).await, Err(StoreError::Sqlite(_))));
        assert_eq!(fs::read_to_string(&path).unwrap(), contents);
    }

    #[tokio::test]
    async fn a_database_from_a_newer_version_keeps_its_rows() {
        let folder = TestFolder::new("newer-database");
        let path = folder.path().join("plugins.sqlite");
        let store = Store::open(&path).await.unwrap();
        store.set(&id("a.a"), "key", "1").await.unwrap();

        let newer_migration = sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
             VALUES (999, 'from the future', TRUE, x'00', 0)",
        );

        newer_migration.execute(&store.pool).await.unwrap();
        store.pool.close().await;
        let before = fs::read(&path).unwrap();

        assert!(matches!(Store::open(&path).await, Err(StoreError::Migrate(_))));
        assert_eq!(fs::read(&path).unwrap(), before);

        let pool = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&path)).await.unwrap();
        let value: String = sqlx::query_scalar("SELECT value FROM storage").fetch_one(&pool).await.unwrap();
        pool.close().await;

        assert_eq!(value, "1");
    }

    #[tokio::test]
    async fn a_database_from_before_the_cards_keeps_its_rows() {
        let folder = TestFolder::new("older-database");
        let path = folder.path().join("plugins.sqlite");
        let options = SqliteConnectOptions::new().filename(&path).create_if_missing(true);
        let pool = SqlitePool::connect_with(options).await.unwrap();
        let older_migrations = sqlx::migrate!("./migrations").iter().take(2).cloned().collect();
        Migrator::with_migrations(older_migrations).run(&pool).await.unwrap();
        let older = Store { pictures: pool.clone(), history: pool.clone(), pool };
        older.set(&id("a.a"), "key", "1").await.unwrap();
        older.set_last_source("movie:1", &source("a.a", "web")).await.unwrap();
        older.set_position(&file_key("s1e1"), POSITION).await.unwrap();
        older.set_playback_prefs(&release_key("hd"), "{}").await.unwrap();
        older.pool.close().await;

        let store = Store::open(&path).await.unwrap();

        assert_eq!(store.get(&id("a.a"), "key").await.unwrap().as_deref(), Some("1"));
        assert_eq!(store.last_source("movie:1").await.unwrap(), Some(source("a.a", "web")));
        assert_eq!(store.positions(&source("a.a", "web"), CARD).await.unwrap()["s1e1"], POSITION);
        assert_eq!(store.playback_prefs(&release_key("hd")).await.unwrap().as_deref(), Some("{}"));
        assert_eq!(store.listed_cards().await.unwrap(), []);
        assert_eq!(store.watched_cards(1).await.unwrap(), []);
        store.pool.close().await;
    }

    #[tokio::test]
    async fn plugins_do_not_see_each_other() {
        let store = Store::memory().await;
        let first = id("a.a");
        let second = id("b.b");

        store.set(&first, "key", "1").await.unwrap();
        store.set(&second, "key", "2").await.unwrap();
        store.set(&first, "key", "3").await.unwrap();

        assert_eq!(store.get(&first, "key").await.unwrap().as_deref(), Some("3"));
        assert_eq!(store.get(&second, "key").await.unwrap().as_deref(), Some("2"));

        store.forget(&first).await.unwrap();

        assert_eq!(store.keys(&first).await.unwrap(), Vec::<String>::new());
        assert_eq!(store.keys(&second).await.unwrap(), ["key"]);
    }

    #[tokio::test]
    async fn the_quota_counts_everything_but_the_value_being_replaced() {
        let store = Store::memory().await;
        let plugin = id("a.a");
        let half = "x".repeat(QUOTA_BYTES / 2);

        store.set(&plugin, "a", &half).await.unwrap();

        assert!(matches!(store.set(&plugin, "b", &half).await, Err(StoreError::Full)));

        store.set(&plugin, "a", &half).await.unwrap();
        store.set(&id("b.b"), "b", &half).await.unwrap();
        store.remove(&plugin, "a").await.unwrap();
        store.set(&plugin, "b", &half).await.unwrap();

        assert_eq!(store.keys(&plugin).await.unwrap(), ["b"]);
    }

    #[tokio::test]
    async fn the_last_source_goes_away_with_its_plugin() {
        let store = Store::memory().await;
        let earlier = SourceId { plugin: id("a.a"), source: "sd".to_owned() };
        let last = SourceId { plugin: id("a.a"), source: "hd".to_owned() };

        store.set_last_source("movie:1", &earlier).await.unwrap();
        store.set_last_source("movie:1", &last).await.unwrap();

        assert_eq!(store.last_source("movie:1").await.unwrap(), Some(last));
        assert_eq!(store.last_source("movie:2").await.unwrap(), None);

        store.forget(&id("a.a")).await.unwrap();

        assert_eq!(store.last_source("movie:1").await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_forgotten_last_source_leaves_the_other_titles_theirs() {
        let store = Store::memory().await;
        let last = source("a.a", "web");
        store.set_last_source("movie:1", &last).await.unwrap();
        store.set_last_source("movie:2", &last).await.unwrap();

        store.forget_last_source("movie:1").await.unwrap();

        assert_eq!(store.last_source("movie:1").await.unwrap(), None);
        assert_eq!(store.last_source("movie:2").await.unwrap(), Some(last));
    }

    #[tokio::test]
    async fn the_positions_of_a_card_come_back_by_file() {
        let store = Store::memory().await;
        let start = Position { time: Duration::ZERO, duration: DURATION };
        store.set_position(&file_key("s1e1"), POSITION).await.unwrap();
        store.set_position(&file_key("s1e2"), start).await.unwrap();

        let positions = store.positions(&source("a.a", "web"), CARD).await.unwrap();

        let expected = HashMap::from([("s1e1".to_owned(), POSITION), ("s1e2".to_owned(), start)]);
        assert_eq!(positions, expected);
    }

    #[tokio::test]
    async fn a_new_position_replaces_the_old_one() {
        let store = Store::memory().await;
        let file = file_key("s1e1");
        let earlier = Position { time: Duration::from_secs(10), duration: DURATION };
        store.set_position(&file, earlier).await.unwrap();

        store.set_position(&file, POSITION).await.unwrap();

        let positions = store.positions(&file.source, CARD).await.unwrap();
        assert_eq!(positions[&file.file], POSITION);
    }

    #[tokio::test]
    async fn another_card_does_not_see_the_positions() {
        let store = Store::memory().await;
        store.set_position(&file_key("s1e1"), POSITION).await.unwrap();

        let positions = store.positions(&source("a.a", "web"), "tv:2").await.unwrap();

        assert_eq!(positions, HashMap::new());
    }

    #[tokio::test]
    async fn another_plugin_does_not_see_the_positions() {
        let store = Store::memory().await;
        store.set_position(&file_key("s1e1"), POSITION).await.unwrap();

        let positions = store.positions(&source("b.b", "web"), CARD).await.unwrap();

        assert_eq!(positions, HashMap::new());
    }

    #[tokio::test]
    async fn another_source_of_the_plugin_does_not_see_the_positions() {
        let store = Store::memory().await;
        store.set_position(&file_key("s1e1"), POSITION).await.unwrap();

        let positions = store.positions(&source("a.a", "archive"), CARD).await.unwrap();

        assert_eq!(positions, HashMap::new());
    }

    #[tokio::test]
    async fn new_playback_prefs_replace_the_old_ones() {
        let store = Store::memory().await;
        let release = release_key("hd");
        store.set_playback_prefs(&release, r#"{"speed":1.5}"#).await.unwrap();

        store.set_playback_prefs(&release, r#"{"speed":2}"#).await.unwrap();

        let prefs = store.playback_prefs(&release).await.unwrap();
        assert_eq!(prefs.as_deref(), Some(r#"{"speed":2}"#));
    }

    #[tokio::test]
    async fn another_release_does_not_see_the_playback_prefs() {
        let store = Store::memory().await;
        store.set_playback_prefs(&release_key("hd"), "{}").await.unwrap();

        let prefs = store.playback_prefs(&release_key("sd")).await.unwrap();

        assert_eq!(prefs, None);
    }

    #[tokio::test]
    async fn another_source_of_the_plugin_does_not_see_the_playback_prefs() {
        let store = Store::memory().await;
        let release = release_key("hd");
        store.set_playback_prefs(&release, "{}").await.unwrap();

        let same_release = ReleaseKey { source: source("a.a", "archive"), ..release };
        let prefs = store.playback_prefs(&same_release).await.unwrap();

        assert_eq!(prefs, None);
    }

    #[tokio::test]
    async fn positions_outlive_their_plugin() {
        let store = Store::memory().await;
        let file = file_key("s1e1");
        store.set_position(&file, POSITION).await.unwrap();

        store.forget(&file.source.plugin).await.unwrap();

        let positions = store.positions(&file.source, CARD).await.unwrap();
        assert_eq!(positions[&file.file], POSITION);
    }

    #[tokio::test]
    async fn playback_prefs_outlive_their_plugin() {
        let store = Store::memory().await;
        let release = release_key("hd");
        store.set_playback_prefs(&release, "{}").await.unwrap();

        store.forget(&release.source.plugin).await.unwrap();

        let prefs = store.playback_prefs(&release).await.unwrap();
        assert_eq!(prefs.as_deref(), Some("{}"));
    }
}
