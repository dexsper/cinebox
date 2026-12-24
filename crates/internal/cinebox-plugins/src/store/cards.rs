//! The cards of plugins in the lists and in the history of the user. Titles of TMDB are in the database of the app.

use futures_util::TryStreamExt;
use futures_util::stream::BoxStream;
use serde_json::json;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};

use super::{Store, StoreError};
use crate::manifest::PluginId;
use crate::registry::{CardMark, ListedCard, WatchedCard};
use crate::section::{Card, CardId};

/// A card as both columns have it.
struct Texts {
    /// What stays without the plugin.
    payload: String,

    /// `None` when the plugin gave no more than that.
    given: Option<String>,
}

impl Texts {
    fn of(card: &Card) -> Self {
        let given = card.kept();
        let outliving = given.outliving();
        let has_more = *given != outliving;

        Self { payload: json!(outliving).to_string(), given: has_more.then(|| json!(given).to_string()) }
    }
}

impl Store {
    /// The cards with a mark, the last changed first.
    pub(crate) async fn listed_cards(&self) -> Result<Vec<ListedCard>, StoreError> {
        let query = sqlx::query(
            "SELECT plugin, id, COALESCE(given, payload) AS payload, status, is_liked, updated_at FROM card_mark \
             ORDER BY updated_at DESC, rowid DESC",
        );

        read_rows(query.fetch(&self.pool), usize::MAX, read_listed).await
    }

    /// An empty mark takes the card out of the lists.
    pub(crate) async fn set_card_mark(
        &self,
        plugin: &PluginId,
        card: &Card,
        mark: &CardMark,
    ) -> Result<(), StoreError> {
        let id = own_id(card)?;

        if mark.is_empty() {
            let query = sqlx::query("DELETE FROM card_mark WHERE plugin = ? AND id = ?");
            query.bind(plugin.as_str()).bind(id).execute(&self.pool).await?;

            return Ok(());
        }

        let query = sqlx::query(
            "INSERT INTO card_mark (plugin, id, payload, given, status, is_liked, updated_at) \
             VALUES (?, ?, ?, ?, ?, ?, unixepoch()) \
             ON CONFLICT (plugin, id) DO UPDATE SET \
                 payload = excluded.payload, given = excluded.given, status = excluded.status, \
                 is_liked = excluded.is_liked, updated_at = excluded.updated_at",
        );

        let Texts { payload, given } = Texts::of(card);
        let query = query.bind(plugin.as_str()).bind(id).bind(payload).bind(given);
        query.bind(&mark.status).bind(mark.is_liked).execute(&self.pool).await?;

        Ok(())
    }

    /// The history, the last watched first.
    pub(crate) async fn watched_cards(&self, limit: usize) -> Result<Vec<WatchedCard>, StoreError> {
        let query = sqlx::query(
            "SELECT plugin, id, COALESCE(given, payload) AS payload, updated_at FROM watched_card \
             ORDER BY updated_at DESC, rowid DESC",
        );

        read_rows(query.fetch(&self.history), limit, read_watched).await
    }

    pub(crate) async fn note_watched(&self, plugin: &PluginId, card: &Card) -> Result<(), StoreError> {
        // Not an update: the new row goes before the others of the same second.
        let query = sqlx::query(
            "INSERT OR REPLACE INTO watched_card (plugin, id, payload, given, updated_at) \
             VALUES (?, ?, ?, ?, unixepoch())",
        );

        let Texts { payload, given } = Texts::of(card);
        let query = query.bind(plugin.as_str()).bind(own_id(card)?).bind(payload).bind(given);
        query.execute(&self.pool).await?;

        Ok(())
    }
}

/// Take out of the cards of `plugin` what only the plugin could use, and what may hold a token.
pub(super) async fn strip_cards(connection: &mut SqliteConnection, plugin: &PluginId) -> Result<(), StoreError> {
    let statements = [
        "UPDATE card_mark SET given = NULL WHERE plugin = ? AND given IS NOT NULL",
        "UPDATE watched_card SET given = NULL WHERE plugin = ? AND given IS NOT NULL",
    ];

    for statement in statements {
        sqlx::query(statement).bind(plugin.as_str()).execute(&mut *connection).await?;
    }

    Ok(())
}

fn own_id(card: &Card) -> Result<&str, StoreError> {
    match &card.id {
        CardId::Own(id) => Ok(id),
        CardId::Tmdb { .. } => Err(StoreError::TmdbCard),
    }
}

/// `None` when the value is not what the app writes there.
fn column<'row, T>(row: &'row SqliteRow, name: &str) -> Option<T>
where
    T: sqlx::Decode<'row, sqlx::Sqlite> + sqlx::Type<sqlx::Sqlite>,
{
    row.try_get(name).ok()
}

/// `None` for a damaged row.
fn read_watched(row: &SqliteRow) -> Option<WatchedCard> {
    let id: String = column(row, "id")?;
    let plugin: String = column(row, "plugin")?;
    let payload: String = column(row, "payload")?;

    // The error is not passed on, because it may quote the card.
    let card: Card = serde_json::from_str(&payload).ok()?;

    if card.id != CardId::Own(id) || card.title.is_none() {
        return None;
    }

    Some(WatchedCard { plugin: PluginId::parse(&plugin)?, card, updated_at: column(row, "updated_at")? })
}

/// `None` for a damaged row.
fn read_listed(row: &SqliteRow) -> Option<ListedCard> {
    let WatchedCard { plugin, card, updated_at } = read_watched(row)?;
    let mark = CardMark { status: column(row, "status")?, is_liked: column(row, "is_liked")? };

    Some(ListedCard { plugin, card, mark, updated_at })
}

/// The first `limit` cards. Damaged rows are passed over and do not count.
async fn read_rows<T>(
    mut rows: BoxStream<'_, Result<SqliteRow, sqlx::Error>>,
    limit: usize,
    read: impl Fn(&SqliteRow) -> Option<T>,
) -> Result<Vec<T>, StoreError> {
    let mut cards = Vec::new();
    let mut damaged_count = 0;

    while cards.len() < limit {
        let Some(row) = rows.try_next().await? else { break };

        match read(&row) {
            Some(card) => cards.push(card),
            None => damaged_count += 1,
        }
    }

    if damaged_count > 0 {
        tracing::warn!(damaged_count, "stored cards are damaged and not shown");
    }

    Ok(cards)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::registry::Origin;
    use crate::section::{CardPlay, CardShape, Poster, TitleKind};
    use crate::source::SourceFile;
    use crate::test_folder::TestFolder;

    const LIKED: CardMark = CardMark { status: None, is_liked: true };

    fn plugin(text: &str) -> PluginId {
        PluginId::parse(text).unwrap()
    }

    fn card(id: &str) -> Card {
        Card {
            id: CardId::Own(id.to_owned()),
            title: Some("News".to_owned()),
            poster: Poster::parse("https://cdn.example.com/news.jpg?token=abc"),
            shape: CardShape::Wide,
            note: Some("Live".to_owned()),
            play: None,
            origin: Origin::default(),
        }
    }

    fn playing_card(id: &str) -> Card {
        let file: SourceFile = serde_json::from_value(json!({ "id": "1", "title": "Live", "token": "abc" })).unwrap();

        Card { play: Some(CardPlay { source: "hd".to_owned(), file }), ..card(id) }
    }

    fn film() -> Card {
        Card { id: CardId::Tmdb { kind: TitleKind::Movie, id: 603 }, ..card("news") }
    }

    fn planned() -> CardMark {
        CardMark { status: Some("planned".to_owned()), is_liked: false }
    }

    async fn like(store: &Store, id: &str) {
        store.set_card_mark(&plugin("a.a"), &card(id), &LIKED).await.unwrap();
    }

    async fn watch(store: &Store, id: &str) {
        store.note_watched(&plugin("a.a"), &card(id)).await.unwrap();
    }

    /// Runs `sql`, as a time long ago or a broken disk would.
    async fn tamper(store: &Store, sql: &'static str) {
        let done = sqlx::query(sql).execute(&store.pool).await.unwrap();

        assert_ne!(done.rows_affected(), 0);
    }

    fn id_of(card: &Card) -> &str {
        own_id(card).unwrap()
    }

    async fn listed_ids(store: &Store) -> Vec<String> {
        let listed = store.listed_cards().await.unwrap();

        listed.iter().map(|listed| id_of(&listed.card).to_owned()).collect()
    }

    async fn watched_ids(store: &Store, limit: usize) -> Vec<String> {
        let watched = store.watched_cards(limit).await.unwrap();

        watched.iter().map(|watched| id_of(&watched.card).to_owned()).collect()
    }

    #[tokio::test]
    async fn a_marked_card_comes_back_whole() {
        let store = Store::memory().await;
        let mark = CardMark { is_liked: true, ..planned() };
        store.set_card_mark(&plugin("a.a"), &playing_card("news"), &mark).await.unwrap();
        tamper(&store, "UPDATE card_mark SET updated_at = 100").await;

        let listed = store.listed_cards().await.unwrap();

        assert_eq!(listed, [ListedCard { plugin: plugin("a.a"), card: playing_card("news"), mark, updated_at: 100 }]);
    }

    #[tokio::test]
    async fn a_new_mark_replaces_the_old_one_with_the_card() {
        let store = Store::memory().await;
        like(&store, "news").await;

        let renamed = Card { title: Some("Evening news".to_owned()), ..card("news") };
        store.set_card_mark(&plugin("a.a"), &renamed, &planned()).await.unwrap();

        let listed = store.listed_cards().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!((&listed[0].card, &listed[0].mark), (&renamed, &planned()));
    }

    #[tokio::test]
    async fn an_empty_mark_takes_the_card_out_of_the_lists() {
        let store = Store::memory().await;
        like(&store, "news").await;
        like(&store, "films").await;

        store.set_card_mark(&plugin("a.a"), &card("news"), &CardMark::default()).await.unwrap();

        assert_eq!(listed_ids(&store).await, ["films"]);
    }

    #[tokio::test]
    async fn one_id_in_two_plugins_is_two_cards() {
        let store = Store::memory().await;
        like(&store, "news").await;
        store.set_card_mark(&plugin("b.b"), &card("news"), &planned()).await.unwrap();

        store.set_card_mark(&plugin("a.a"), &card("news"), &CardMark::default()).await.unwrap();

        let listed = store.listed_cards().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].plugin, plugin("b.b"));
    }

    #[tokio::test]
    async fn the_last_changed_card_is_the_first() {
        let store = Store::memory().await;
        like(&store, "news").await;
        like(&store, "films").await;
        tamper(&store, "UPDATE card_mark SET updated_at = 100").await;

        assert_eq!(listed_ids(&store).await, ["films", "news"]);

        // The same mark once more counts as a change too, as it does for a title of TMDB.
        like(&store, "news").await;

        assert_eq!(listed_ids(&store).await, ["news", "films"]);
    }

    #[tokio::test]
    async fn the_last_watched_card_is_the_first() {
        let store = Store::memory().await;
        watch(&store, "news").await;
        watch(&store, "films").await;
        watch(&store, "sport").await;
        watch(&store, "news").await;
        tamper(&store, "UPDATE watched_card SET updated_at = 100").await;

        let watched = store.watched_cards(2).await.unwrap();

        let entry = |id: &str| WatchedCard { plugin: plugin("a.a"), card: card(id), updated_at: 100 };
        assert_eq!(watched, [entry("news"), entry("sport")]);
    }

    /// Something else holds the database, so that a write takes as long as it is allowed to.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_history_does_not_wait_for_the_writes() {
        let folder = TestFolder::new("busy-history");
        let path = folder.path().join("plugins.sqlite");
        let store = Store::open(&path).await.unwrap();
        watch(&store, "news").await;
        let other = Store::open(&path).await.unwrap();
        let held = other.pool.begin_with("BEGIN IMMEDIATE").await.unwrap();

        // As many as there are connections.
        let writes = async { tokio::join!(watch(&store, "films"), like(&store, "films")) };
        let read = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            tokio::time::timeout(Duration::from_secs(1), watched_ids(&store, 5)).await
        };

        let watched = tokio::select! {
            _ = writes => panic!("the database is held"),
            watched = read => watched,
        };

        assert_eq!(watched.unwrap(), ["news"]);
        held.rollback().await.unwrap();
    }

    #[tokio::test]
    async fn a_title_of_tmdb_is_refused() {
        let store = Store::memory().await;

        let marked = store.set_card_mark(&plugin("a.a"), &film(), &LIKED).await;
        let watched = store.note_watched(&plugin("a.a"), &film()).await;

        assert!(matches!(marked, Err(StoreError::TmdbCard)), "{marked:?}");
        assert!(matches!(watched, Err(StoreError::TmdbCard)), "{watched:?}");
        assert_eq!(listed_ids(&store).await, [""; 0]);
    }

    #[tokio::test]
    async fn damaged_rows_do_not_hide_the_others() {
        for damage in [
            "UPDATE watched_card SET given = '{' WHERE id = 'news'",
            "UPDATE watched_card SET given = x'FF' WHERE id = 'news'",
            "UPDATE watched_card SET given = json_remove(given, '$.title') WHERE id = 'news'",
            "UPDATE watched_card SET plugin = 'A' WHERE id = 'news'",
            "UPDATE watched_card SET id = 'other' WHERE id = 'news'",
            "UPDATE watched_card SET updated_at = 'today' WHERE id = 'news'",
        ] {
            let store = Store::memory().await;
            watch(&store, "films").await;
            watch(&store, "news").await;
            tamper(&store, damage).await;

            assert_eq!(watched_ids(&store, 1).await, ["films"], "{damage}");
        }
    }

    #[tokio::test]
    async fn a_damaged_mark_does_not_hide_the_others() {
        let store = Store::memory().await;
        like(&store, "films").await;
        like(&store, "news").await;
        tamper(&store, "UPDATE card_mark SET status = x'FF' WHERE id = 'news'").await;

        assert_eq!(listed_ids(&store).await, ["films"]);
    }

    #[tokio::test]
    async fn cards_outlive_their_plugin_without_what_only_it_could_use() {
        let store = Store::memory().await;

        for owner in ["a.a", "b.b"] {
            store.set_card_mark(&plugin(owner), &playing_card("news"), &LIKED).await.unwrap();
            store.note_watched(&plugin(owner), &playing_card("news")).await.unwrap();
        }

        tamper(&store, "UPDATE card_mark SET updated_at = 100").await;
        tamper(&store, "UPDATE watched_card SET updated_at = 100").await;

        store.forget(&plugin("a.a")).await.unwrap();

        let kept = [(plugin("b.b"), playing_card("news"), 100), (plugin("a.a"), playing_card("news").outliving(), 100)];
        let listed = store.listed_cards().await.unwrap().into_iter();
        let watched = store.watched_cards(10).await.unwrap().into_iter();
        assert_eq!(listed.map(|entry| (entry.plugin, entry.card, entry.updated_at)).collect::<Vec<_>>(), kept);
        assert_eq!(watched.map(|entry| (entry.plugin, entry.card, entry.updated_at)).collect::<Vec<_>>(), kept);
    }

    #[tokio::test]
    async fn what_nobody_can_read_goes_away_with_the_plugin_too() {
        let store = Store::memory().await;
        like(&store, "news").await;
        watch(&store, "news").await;
        tamper(&store, "UPDATE card_mark SET given = '{\"play\": \"abc'").await;
        tamper(&store, "UPDATE watched_card SET given = '{\"play\": \"abc'").await;

        store.forget(&plugin("a.a")).await.unwrap();

        let count = "SELECT (SELECT COUNT(given) FROM card_mark) + (SELECT COUNT(given) FROM watched_card)";
        let left: i64 = sqlx::query_scalar(count).fetch_one(&store.pool).await.unwrap();
        assert_eq!(left, 0);
        assert_eq!(listed_ids(&store).await, ["news"]);
        assert_eq!(watched_ids(&store, 1).await, ["news"]);
    }

    #[tokio::test]
    async fn a_card_that_was_kept_without_its_plugin_is_stored_once() {
        let store = Store::memory().await;

        store.note_watched(&plugin("a.a"), &playing_card("news").outliving()).await.unwrap();

        let count = "SELECT COUNT(given) FROM watched_card";
        let given: i64 = sqlx::query_scalar(count).fetch_one(&store.pool).await.unwrap();
        assert_eq!(given, 0);
        assert_eq!(store.watched_cards(1).await.unwrap()[0].card, playing_card("news").outliving());
    }
}
