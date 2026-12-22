//! `plugins.sqlite`: what plugins keep for themselves, and which source each title was last played from.

use std::path::Path;
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};

use crate::MEBIBYTE;
use crate::manifest::PluginId;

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
}

/// The source a title was last played from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastSource {
    pub plugin: PluginId,

    /// Id of the source inside the plugin.
    pub source: String,
}

#[derive(Debug, Clone)]
pub(crate) struct Store {
    pool: SqlitePool,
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

        Self::connect(SqlitePoolOptions::new().max_connections(MAX_CONNECTIONS), options).await
    }

    #[cfg(test)]
    pub(crate) async fn memory() -> Self {
        let options = SqliteConnectOptions::new().in_memory(true);

        Self::connect(SqlitePoolOptions::new().max_connections(1), options).await.unwrap()
    }

    async fn connect(pool: SqlitePoolOptions, options: SqliteConnectOptions) -> Result<Self, StoreError> {
        let pool = pool.connect_with(options).await?;
        sqlx::migrate!("./migrations").run(&pool).await?;

        Ok(Self { pool })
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

    /// Erase everything about `plugin`, from the files too.
    pub(crate) async fn forget(&self, plugin: &PluginId) -> Result<(), StoreError> {
        let mut transaction = self.pool.begin().await?;

        for statement in ["DELETE FROM storage WHERE plugin = ?", "DELETE FROM last_source WHERE plugin = ?"] {
            sqlx::query(statement).bind(plugin.as_str()).execute(&mut *transaction).await?;
        }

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
    pub(crate) async fn last_source(&self, title: &str) -> Result<Option<LastSource>, StoreError> {
        let query = sqlx::query_as::<_, (String, String)>("SELECT plugin, source FROM last_source WHERE title = ?");
        let found = query.bind(title).fetch_optional(&self.pool).await?;

        Ok(found.and_then(|(plugin, source)| Some(LastSource { plugin: PluginId::parse(&plugin)?, source })))
    }

    pub(crate) async fn set_last_source(&self, title: &str, last: &LastSource) -> Result<(), StoreError> {
        let query = sqlx::query(
            "INSERT INTO last_source (title, plugin, source) VALUES (?, ?, ?) \
             ON CONFLICT (title) DO UPDATE SET plugin = excluded.plugin, source = excluded.source",
        );

        query.bind(title).bind(last.plugin.as_str()).bind(&last.source).execute(&self.pool).await?;

        Ok(())
    }
}

fn as_integer(bytes: usize) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::test_folder::TestFolder;

    fn id(text: &str) -> PluginId {
        PluginId::parse(text).unwrap()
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
        let earlier = LastSource { plugin: id("a.a"), source: "sd".to_owned() };
        let last = LastSource { plugin: id("a.a"), source: "hd".to_owned() };

        store.set_last_source("movie:1", &earlier).await.unwrap();
        store.set_last_source("movie:1", &last).await.unwrap();

        assert_eq!(store.last_source("movie:1").await.unwrap(), Some(last));
        assert_eq!(store.last_source("movie:2").await.unwrap(), None);

        store.forget(&id("a.a")).await.unwrap();

        assert_eq!(store.last_source("movie:1").await.unwrap(), None);
    }
}
