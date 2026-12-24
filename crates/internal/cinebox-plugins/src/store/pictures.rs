//! The pictures of plugin cards, byte for byte as their servers gave them. Those of a removed plugin stay for its cards.

use std::error::Error;
use std::time::Duration;

use sqlx::SqliteConnection;

use super::{Store, StoreError, as_integer};
use crate::MEBIBYTE;
use crate::manifest::PluginId;
use crate::section::PictureHash;

const MAX_TOTAL_BYTES: usize = 256 * MEBIBYTE;
const MAX_AGE: Duration = Duration::from_hours(30 * 24);

/// How long an old picture is left alone after the last try to renew it, whatever came of that.
const RENEWAL_INTERVAL: Duration = Duration::from_hours(24);

/// A picture is noted as used at most once in this time: a note waits for the disk, and a grid shows dozens at once.
const USE_PRECISION: Duration = Duration::from_hours(1);

/// Names a picture. One address is another picture for another plugin, which may not even reach it.
#[derive(Clone, Copy)]
pub(crate) struct PictureKey<'a> {
    pub(crate) plugin: &'a PluginId,

    pub(crate) address: &'a PictureHash,
}

pub(crate) struct CachedPicture {
    pub(crate) bytes: Vec<u8>,

    /// The server may have another one by now, and it is time to ask: see [`Store::claim_renewal`].
    pub(crate) is_old: bool,
}

impl Store {
    pub(crate) async fn picture(&self, key: &PictureKey<'_>) -> Result<Option<CachedPicture>, StoreError> {
        let query = sqlx::query_as::<_, (Vec<u8>, bool, bool)>(
            "SELECT bytes, renew_at <= unixepoch(), accessed_at <= unixepoch() - ? \
             FROM picture WHERE plugin = ? AND address = ?",
        );

        let query = query.bind(as_seconds(USE_PRECISION));
        let query = query.bind(key.plugin.as_str()).bind(key.address.as_str());

        let Some((bytes, is_old, is_use_due)) = query.fetch_optional(&self.pictures).await? else { return Ok(None) };

        if is_use_due && let Err(error) = self.note_use(key).await {
            // A full disk is no reason to show nothing.
            let error: &dyn Error = &error;
            tracing::warn!(plugin = %key.plugin, error, "cannot note that a picture is used");
        }

        Ok(Some(CachedPicture { bytes, is_old }))
    }

    async fn note_use(&self, key: &PictureKey<'_>) -> Result<(), StoreError> {
        let query = sqlx::query("UPDATE picture SET accessed_at = unixepoch() WHERE plugin = ? AND address = ?");
        query.bind(key.plugin.as_str()).bind(key.address.as_str()).execute(&self.pictures).await?;

        Ok(())
    }

    /// Whether the caller is the one to renew the picture. It is not old for a while then, so that nobody else asks the
    /// server too, and that one that does not answer is not asked every time the picture is shown.
    pub(crate) async fn claim_renewal(&self, key: &PictureKey<'_>) -> Result<bool, StoreError> {
        let query = sqlx::query(
            "UPDATE picture SET renew_at = unixepoch() + ? \
             WHERE plugin = ? AND address = ? AND renew_at <= unixepoch()",
        );

        let query = query.bind(as_seconds(RENEWAL_INTERVAL)).bind(key.plugin.as_str()).bind(key.address.as_str());

        Ok(query.execute(&self.pictures).await?.rows_affected() > 0)
    }

    /// The longest unused pictures give way to the new one.
    pub(crate) async fn keep_picture(&self, key: &PictureKey<'_>, bytes: &[u8]) -> Result<(), StoreError> {
        self.keep_picture_within(key, bytes, MAX_TOTAL_BYTES).await
    }

    async fn keep_picture_within(
        &self,
        key: &PictureKey<'_>,
        bytes: &[u8],
        max_total_bytes: usize,
    ) -> Result<(), StoreError> {
        let mut transaction = self.pictures.begin().await?;

        let query = sqlx::query(
            "INSERT OR REPLACE INTO picture (plugin, address, size, renew_at, accessed_at, bytes) \
             VALUES (?, ?, ?, unixepoch() + ?, unixepoch(), ?)",
        );

        let query = query.bind(key.plugin.as_str()).bind(key.address.as_str()).bind(as_integer(bytes.len()));
        query.bind(as_seconds(MAX_AGE)).bind(bytes).execute(&mut *transaction).await?;
        evict(&mut transaction, max_total_bytes).await?;
        transaction.commit().await?;

        Ok(())
    }

    /// Makes every picture look as if it had been downloaded long ago.
    #[cfg(test)]
    pub(crate) async fn age_pictures(&self) {
        sqlx::query("UPDATE picture SET renew_at = 100").execute(&self.pictures).await.unwrap();
    }
}

/// Keeps the last used pictures that fit into `max_total_bytes` together.
async fn evict(connection: &mut SqliteConnection, max_total_bytes: usize) -> Result<(), StoreError> {
    let query = sqlx::query(
        "DELETE FROM picture WHERE rowid IN ( \
             SELECT rowid FROM ( \
                 SELECT rowid, SUM(size) OVER (ORDER BY accessed_at DESC, rowid DESC) AS size_so_far FROM picture \
             ) WHERE size_so_far > ? \
         )",
    );

    query.bind(as_integer(max_total_bytes)).execute(connection).await?;

    Ok(())
}

fn as_seconds(duration: Duration) -> i64 {
    i64::try_from(duration.as_secs()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;
    use crate::registry::{FileKey, Position};
    use crate::section::Poster;
    use crate::store::SourceId;
    use crate::test_folder::TestFolder;

    const PICTURE: &[u8] = b"\xFF\xD8\xFF picture";
    const ROW_LEN: usize = 60;

    fn plugin(text: &str) -> PluginId {
        PluginId::parse(text).unwrap()
    }

    fn address(name: &str) -> PictureHash {
        Poster::parse(&format!("https://cdn.example.com/{name}?token=abc")).unwrap().hash()
    }

    /// Puts three pictures of 10 bytes into a cache of 30, used in the order of their names.
    async fn full_cache(plugin: &PluginId) -> Store {
        let store = Store::memory().await;

        for (name, used_at) in [("1.jpg", 100), ("2.jpg", 200), ("3.jpg", 300)] {
            let key = PictureKey { plugin, address: &address(name) };
            store.keep_picture_within(&key, &[0; 10], 30).await.unwrap();
            set_used_at(&store, &key, used_at).await;
        }

        store
    }

    async fn set_used_at(store: &Store, key: &PictureKey<'_>, used_at: i64) {
        let query = sqlx::query("UPDATE picture SET accessed_at = ? WHERE address = ?");

        query.bind(used_at).bind(key.address.as_str()).execute(&store.pool).await.unwrap();
    }

    async fn kept(store: &Store, plugin: &PluginId, names: &[&str]) -> Vec<bool> {
        let mut kept = Vec::new();

        for name in names {
            let key = PictureKey { plugin, address: &address(name) };
            kept.push(store.picture(&key).await.unwrap().is_some());
        }

        kept
    }

    #[tokio::test]
    async fn a_picture_comes_back_as_it_was() {
        let store = Store::memory().await;
        let key = PictureKey { plugin: &plugin("a.a"), address: &address("1.jpg") };
        store.keep_picture(&key, b"earlier").await.unwrap();
        store.keep_picture(&key, PICTURE).await.unwrap();

        let cached = store.picture(&key).await.unwrap().unwrap();

        assert_eq!((cached.bytes.as_slice(), cached.is_old), (PICTURE, false));
    }

    #[tokio::test]
    async fn another_plugin_does_not_see_the_picture() {
        let store = Store::memory().await;
        let key = PictureKey { plugin: &plugin("a.a"), address: &address("1.jpg") };
        store.keep_picture(&key, PICTURE).await.unwrap();

        assert_eq!(kept(&store, &plugin("b.b"), &["1.jpg"]).await, [false]);
    }

    #[tokio::test]
    async fn a_picture_grows_old() {
        let store = Store::memory().await;
        let key = PictureKey { plugin: &plugin("a.a"), address: &address("1.jpg") };
        store.keep_picture(&key, PICTURE).await.unwrap();
        store.age_pictures().await;

        let cached = store.picture(&key).await.unwrap().unwrap();

        assert_eq!((cached.bytes.as_slice(), cached.is_old), (PICTURE, true));
    }

    #[tokio::test]
    async fn an_old_picture_is_renewed_by_one() {
        let store = Store::memory().await;
        let key = PictureKey { plugin: &plugin("a.a"), address: &address("1.jpg") };
        store.keep_picture(&key, PICTURE).await.unwrap();
        let while_new = store.claim_renewal(&key).await.unwrap();
        store.age_pictures().await;

        let claims = [store.claim_renewal(&key).await.unwrap(), store.claim_renewal(&key).await.unwrap()];

        assert_eq!((while_new, claims), (false, [true, false]));
        assert!(!store.picture(&key).await.unwrap().unwrap().is_old);
    }

    #[tokio::test]
    async fn the_longest_unused_pictures_give_way_to_a_new_one() {
        let plugin = plugin("a.a");
        let store = full_cache(&plugin).await;
        let key = PictureKey { plugin: &plugin, address: &address("4.jpg") };

        store.keep_picture_within(&key, &[0; 11], 30).await.unwrap();

        assert_eq!(kept(&store, &plugin, &["1.jpg", "2.jpg", "3.jpg", "4.jpg"]).await, [false, false, true, true]);
    }

    #[tokio::test]
    async fn a_picture_that_was_shown_is_not_the_longest_unused() {
        let plugin = plugin("a.a");
        let store = full_cache(&plugin).await;
        let first = PictureKey { plugin: &plugin, address: &address("1.jpg") };
        let fourth = PictureKey { plugin: &plugin, address: &address("4.jpg") };
        store.picture(&first).await.unwrap().unwrap();

        store.keep_picture_within(&fourth, &[0; 10], 30).await.unwrap();

        assert_eq!(kept(&store, &plugin, &["1.jpg", "2.jpg", "3.jpg", "4.jpg"]).await, [true, false, true, true]);
    }

    #[tokio::test]
    async fn pictures_outlive_their_plugin() {
        let plugin = plugin("a.a");
        let store = full_cache(&plugin).await;

        store.forget(&plugin).await.unwrap();

        assert_eq!(kept(&store, &plugin, &["1.jpg", "2.jpg", "3.jpg"]).await, [true, true, true]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn nothing_else_waits_for_a_row_of_pictures() {
        let folder = TestFolder::new("row-of-pictures");
        let store = Store::open(&folder.path().join("plugins.sqlite")).await.unwrap();
        let source = SourceId { plugin: plugin("a.a"), source: "hd".to_owned() };
        let file = FileKey { source: source.clone(), card: "1".to_owned(), file: "1".to_owned() };
        let position = Position { time: Duration::from_secs(1), duration: Duration::from_secs(9) };
        store.set_position(&file, position).await.unwrap();

        let row = (0..ROW_LEN).map(|number| {
            let store = store.clone();

            tokio::spawn(async move {
                let key = PictureKey { plugin: &plugin("a.a"), address: &address(&number.to_string()) };
                store.keep_picture(&key, &vec![7; 300 * 1_024]).await.unwrap();
            })
        });
        let row: Vec<_> = row.collect();

        // Until all of them stand in line.
        sleep(Duration::from_millis(5)).await;

        let positions = store.positions(&source, "1").await.unwrap();

        let stored_count = row.iter().filter(|write| write.is_finished()).count();
        assert_eq!(positions["1"], position);
        assert!(stored_count < ROW_LEN / 2, "the position came after {stored_count} pictures");

        for write in row {
            write.await.unwrap();
        }
    }
}
