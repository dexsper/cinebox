//! TMDB pages, home rows and shelves, read through the local cache.

use std::cmp::Reverse;
use std::slice;
use std::sync::Arc;

use cinebox_core::{
    CacheHit, CacheKey, CatalogItem, HOME_SLOW_TTL, HomeCatalog, HomeRow, HomeRowId, KIND_CARD, KIND_HOME, KIND_MEDIA,
    KIND_PERSON, MediaDetails, MediaKind, PersonDetails, RECENT_ROW_LIMIT, Section, Store, StoreError, TmdbId,
    WatchHistoryEntry, WatchedTitle, language_key, media_cache_id, person_cache_id, poster_paths, unix_now,
};
use cinebox_plugins::{Registry, WatchedCard};
use cinebox_tmdb::{
    DiscoverQuery, SectionRow, ShelfId, ShelfRow, fetch_catalog_item, fetch_catalog_page, fetch_discover_page,
    fetch_home, fetch_media, fetch_person, fetch_search_page, fetch_section, section_rows,
};
use tracing::warn;

use super::{JobError, TmdbCtx};
use crate::app::nav::MediaRef;
use crate::services::watch_saves::{PluginWrite, TitleWrite, WatchSaves};
use crate::title::{PluginCard, TitleCard};

pub(crate) async fn load_catalog_page(
    tmdb: TmdbCtx,
    id: ShelfId,
    page: u32,
) -> Result<cinebox_tmdb::CatalogPage, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_catalog_page(tmdb.api()?, id, page, language, &tmdb.net).await;

    Ok(tmdb.note(fetched)?)
}

pub(crate) async fn load_discover_page(
    tmdb: TmdbCtx,
    query: DiscoverQuery,
    page: u32,
) -> Result<cinebox_tmdb::CatalogPage, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_discover_page(tmdb.api()?, &query, page, language, &tmdb.net).await;

    Ok(tmdb.note(fetched)?)
}

/// Section hub from disk. `fresh` is true when every remote shelf is within its TTL.
pub(crate) async fn cached_section(
    db: Option<Arc<Store>>,
    language: &'static str,
    section: Section,
    history: WatchSaves,
) -> Option<(Vec<ShelfRow>, bool)> {
    let db = db?;
    let language = language_key(Some(language));
    let mut rows = Vec::new();
    let mut fresh = true;
    let mut any = false;

    for row in section_rows(section) {
        let id = ShelfId::Section(section, *row);
        if *row == SectionRow::RecentlyWatched {
            rows.push(recent_in_section(&db, section, &history).await);
            continue;
        }

        let key = id.as_key();
        let cached = db.get_json::<ShelfRow>(CacheKey { language, kind: KIND_HOME, id: &key }).await.ok().flatten();

        // Failures were cached by older versions.
        let loaded = cached.filter(|hit| hit.value.error.is_none());
        let Some(hit) = loaded else {
            fresh = false;
            rows.push(ShelfRow::empty(id));
            continue;
        };

        any = true;
        fresh &= hit.is_fresh(HOME_SLOW_TTL);
        rows.push(hit.value);
    }

    any.then_some((rows, fresh))
}

pub(crate) async fn load_section(
    tmdb: TmdbCtx,
    section: Section,
    db: Option<Arc<Store>>,
    history: WatchSaves,
) -> Result<Vec<ShelfRow>, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_section(tmdb.api()?, section, language, &tmdb.net).await;
    tmdb.note_shelf_errors(fetched.iter().map(|row| row.error.as_deref()));

    let Some(db) = db else {
        return Ok(fetched);
    };

    let lang = language_key(language);
    let mut rows = Vec::with_capacity(fetched.len());
    for row in fetched {
        if row.id == ShelfId::Section(section, SectionRow::RecentlyWatched) {
            rows.push(recent_in_section(&db, section, &history).await);
            continue;
        }

        let key = row.id.as_key();
        if row.error.is_some() {
            rows.push(shelf_instead(&db, lang, row).await);
            continue;
        }

        let paths = poster_paths(&row.items);
        if let Err(error) = db.put_json(CacheKey { language: lang, kind: KIND_HOME, id: &key }, &row, &paths).await {
            warn!(%error, "failed to persist section shelf");
        }

        rows.push(row);
    }

    Ok(rows)
}

/// Like [`home_row_instead`], for a section's shelf.
async fn shelf_instead(db: &Store, lang: &str, failed: ShelfRow) -> ShelfRow {
    let key = failed.id.as_key();
    let error = failed.error.as_deref().unwrap_or_default();
    warn!(shelf = key, error, "section shelf failed to load");

    let cached = db.get_json::<ShelfRow>(CacheKey { language: lang, kind: KIND_HOME, id: &key }).await;
    match cached {
        Ok(Some(hit)) if hit.value.error.is_none() => hit.value,
        _ => failed,
    }
}

/// Does to `titles`, the last watched first, what `write` will do to the history.
fn put_on_top(titles: &mut Vec<WatchedTitle>, write: &TitleWrite) {
    let Some(entry) = write.watched() else { return };

    let place = titles.iter().position(|title| (title.item.kind, title.item.id) == (entry.kind, entry.id));
    let known = place.map(|place| titles.remove(place).item);
    let kept = known.filter(|_| matches!(write, TitleWrite::HistoryWithoutPlace(_)));
    let item = kept.unwrap_or_else(|| entry.as_catalog_item());

    titles.insert(0, WatchedTitle { item, updated_at: unix_now() });
}

/// The titles watched last, of one section or of all, as the disk will have them once `unsaved` is there too, so that
/// nobody has to wait for it. It is from before this call, or a write that ends in between would be missed.
async fn watched_titles(
    db: &Store,
    unsaved: Vec<TitleWrite>,
    section: Option<Section>,
) -> Result<Vec<WatchedTitle>, StoreError> {
    let mut titles = db.watched_titles(RECENT_ROW_LIMIT, section).await?;
    let is_shown = |entry: &WatchHistoryEntry| section.is_none_or(|section| entry.section == section);

    for write in unsaved.iter().filter(|write| write.watched().is_some_and(is_shown)) {
        put_on_top(&mut titles, write);
    }

    // What came from a server whose clock is ahead stays in front, as on the disk.
    titles.sort_by_key(|title| Reverse(title.updated_at));
    titles.truncate(RECENT_ROW_LIMIT);

    Ok(titles)
}

async fn recently_watched(
    db: &Store,
    unsaved: Vec<TitleWrite>,
    section: Option<Section>,
) -> Result<Vec<CatalogItem>, StoreError> {
    let titles = watched_titles(db, unsaved, section).await?;

    Ok(titles.into_iter().map(|title| title.item).collect())
}

async fn recent_in_section(db: &Store, section: Section, history: &WatchSaves) -> ShelfRow {
    let id = ShelfId::Section(section, SectionRow::RecentlyWatched);
    match recently_watched(db, history.unsaved_titles(), Some(section)).await {
        Ok(items) => ShelfRow { id, items, error: None },
        Err(error) => {
            warn!(%error, "failed to load recently watched");
            ShelfRow::empty(id)
        }
    }
}

pub(crate) async fn load_search_page(
    tmdb: TmdbCtx,
    query: String,
    kind: cinebox_tmdb::SearchKind,
    page: u32,
) -> Result<cinebox_tmdb::CatalogPage, JobError> {
    let language = Some(tmdb.language);
    let search = cinebox_tmdb::SearchQuery { text: &query, kind, page };

    let fetched = fetch_search_page(tmdb.api()?, search, language, &tmdb.net).await;

    Ok(tmdb.note(fetched)?)
}

/// What the disk has of Home. Read at once, so that all of it is shown at once.
pub(crate) struct HomeOnDisk {
    pub catalog: HomeCatalog,

    /// The catalog is all fresh.
    pub is_fresh: bool,

    /// As [`watched_with_cards`] gives it. `None` if the plugins were not open, or their history cannot be read.
    pub watched: Option<Vec<TitleCard>>,
}

/// A failed read of the catalog counts as nothing.
pub(crate) async fn cached_home(
    db: Option<Arc<Store>>,
    registry: Option<Arc<Registry>>,
    language: &'static str,
    history: WatchSaves,
) -> Option<HomeOnDisk> {
    let watched = async {
        let watched = watched_with_cards(db.clone(), registry?, history.clone()).await;

        watched.inspect_err(|error| warn!(%error, "failed to read which plugin cards were watched")).ok()
    };

    let (catalog, watched) = tokio::join!(cached_catalog(db.as_deref()?, language, &history), watched);
    let (catalog, is_fresh) = catalog?;

    Some(HomeOnDisk { catalog, is_fresh, watched })
}

async fn cached_catalog(db: &Store, language: &str, history: &WatchSaves) -> Option<(HomeCatalog, bool)> {
    let unsaved = history.unsaved_titles();
    let (mut catalog, is_fresh) = db.home_catalog(language_key(Some(language))).await.ok().flatten()?;

    // The row in the catalog is as the disk has it.
    if !unsaved.is_empty() {
        let recent = recent_on_home(db, unsaved).await;

        if let Some(row) = catalog.rows.iter_mut().find(|row| row.id == recent.id) {
            *row = recent;
        }
    }

    Some((catalog, is_fresh))
}

pub(crate) async fn load_home(
    tmdb: TmdbCtx,
    db: Option<Arc<Store>>,
    history: WatchSaves,
) -> Result<HomeCatalog, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_home(tmdb.api()?, language, &tmdb.net).await;
    tmdb.note_shelf_errors(fetched.rows.iter().map(|row| row.error.as_deref()));

    let Some(db) = db else {
        return Ok(fetched);
    };

    let lang = language_key(language);
    let mut rows = Vec::with_capacity(fetched.rows.len());
    for row in fetched.rows {
        if !row.id.is_remote() && row.id != HomeRowId::RecentlyWatched {
            rows.push(row);
            continue;
        }

        if row.id == HomeRowId::RecentlyWatched {
            rows.push(recent_on_home(&db, history.unsaved_titles()).await);
            continue;
        }

        if row.error.is_some() {
            rows.push(home_row_instead(&db, lang, row).await);
            continue;
        }

        let paths = row.image_paths();
        let saved = db.put_json(CacheKey { language: lang, kind: KIND_HOME, id: row.id.as_key() }, &row, &paths).await;

        if let Err(error) = saved {
            warn!(%error, "failed to persist home row");
        }

        rows.push(row);
    }

    Ok(HomeCatalog { rows })
}

/// The "recently watched" row of Home with the titles of TMDB.
async fn recent_on_home(db: &Store, unsaved: Vec<TitleWrite>) -> HomeRow {
    let id = HomeRowId::RecentlyWatched;
    match recently_watched(db, unsaved, None).await {
        Ok(items) => HomeRow { id, items, error: None },
        Err(error) => {
            warn!(%error, "failed to load recently watched");
            HomeRow::empty(id)
        }
    }
}

/// The cards watched last, as in [`watched_titles`].
async fn watched_cards(
    registry: &Registry,
    unsaved: Vec<PluginWrite>,
) -> Result<Vec<WatchedCard>, cinebox_plugins::StoreError> {
    let mut cards = registry.watched_cards(RECENT_ROW_LIMIT).await?;

    for write in unsaved {
        let Some(watched) = write.watched() else { continue };

        let card = watched.to_card();
        cards.retain(|known| (&known.plugin, &known.card.id) != (&watched.plugin, &card.id));
        cards.insert(0, WatchedCard { plugin: watched.plugin.clone(), card, updated_at: unix_now() });
    }

    Ok(cards)
}

/// The "recently watched" row of Home with the cards of plugins among the titles of TMDB. Empty when the user has
/// watched no such card, because then the row of the catalog is the whole row.
pub(crate) async fn watched_with_cards(
    db: Option<Arc<Store>>,
    registry: Arc<Registry>,
    history: WatchSaves,
) -> Result<Vec<TitleCard>, JobError> {
    let cards = watched_cards(&registry, history.unsaved_cards()).await?;

    if cards.is_empty() {
        return Ok(Vec::new());
    }

    let titles = match db {
        Some(db) => watched_titles(&db, history.unsaved_titles(), None).await?,
        None => Vec::new(),
    };

    Ok(last_watched(titles, cards))
}

/// Both have the last watched first already, which is kept where the times are the same.
fn last_watched(titles: Vec<WatchedTitle>, cards: Vec<WatchedCard>) -> Vec<TitleCard> {
    let titles = titles.into_iter().map(|watched| (watched.updated_at, TitleCard::Tmdb(watched.item)));
    let cards = cards.into_iter().filter_map(|watched| {
        let card = PluginCard::new(watched.plugin, watched.card)?;

        Some((watched.updated_at, TitleCard::Plugin(Box::new(card))))
    });

    let mut watched: Vec<_> = titles.chain(cards).collect();
    watched.sort_by_key(|(updated_at, _)| Reverse(*updated_at));

    watched.into_iter().take(RECENT_ROW_LIMIT).map(|(_, card)| card).collect()
}

/// A row that failed to load is never cached, or every start would show the
/// failure as fresh without asking TMDB again. The last row that did load
/// stands in for it.
async fn home_row_instead(db: &Store, lang: &str, failed: HomeRow) -> HomeRow {
    let error = failed.error.as_deref().unwrap_or_default();
    warn!(row = failed.id.as_key(), error, "home row failed to load");

    let cached = db.get_json::<HomeRow>(CacheKey { language: lang, kind: KIND_HOME, id: failed.id.as_key() }).await;

    match cached {
        Ok(Some(hit)) if hit.value.error.is_none() => hit.value,
        _ => failed,
    }
}

pub(crate) async fn load_media(
    tmdb: TmdbCtx,
    kind: MediaKind,
    id: TmdbId,
    db: Option<Arc<Store>>,
) -> Result<Box<MediaDetails>, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_media(tmdb.api()?, kind, id, language, &tmdb.net).await;
    let mut details = tmdb.note(fetched)?;

    if let Some(db) = db {
        let lang = language_key(language);
        let cache_id = media_cache_id(kind, id);
        let paths = details.image_paths();
        let saved = db.put_json(CacheKey { language: lang, kind: KIND_MEDIA, id: &cache_id }, &details, &paths).await;

        if let Err(error) = saved {
            warn!(%error, "failed to persist media details");
        }
    }

    details.apply_typography();
    Ok(Box::new(details))
}

/// What the disk has of the title, however old. A failed read counts as nothing.
pub(crate) async fn cached_media(
    db: Option<Arc<Store>>,
    language: &'static str,
    media: MediaRef,
) -> Option<CacheHit<Box<MediaDetails>>> {
    let id = media_cache_id(media.kind, media.id);
    let key = CacheKey { language: language_key(Some(language)), kind: KIND_MEDIA, id: &id };
    let CacheHit { mut value, fetched_at } = db?.get_json::<MediaDetails>(key).await.ok().flatten()?;
    value.apply_typography();

    Some(CacheHit { value: Box::new(value), fetched_at })
}

/// What the disk has of the title, however old, or else what TMDB says of it. `None` when the disk has nothing and
/// there is no `tmdb` to ask.
pub(crate) async fn known_media(
    tmdb: Option<TmdbCtx>,
    language: &'static str,
    media: MediaRef,
    db: Option<Arc<Store>>,
) -> Result<Option<Box<MediaDetails>>, JobError> {
    if let Some(hit) = cached_media(db.clone(), language, media).await {
        return Ok(Some(hit.value));
    }

    let Some(tmdb) = tmdb else { return Ok(None) };

    load_media(tmdb, media.kind, media.id, db).await.map(Some)
}

/// What the disk has of `titles`, however old. Without a database it has none of them.
pub(crate) async fn cached_cards(
    db: Option<Arc<Store>>,
    language: &'static str,
    titles: Vec<MediaRef>,
) -> Vec<(MediaRef, Option<CacheHit<CatalogItem>>)> {
    let mut found = Vec::with_capacity(titles.len());

    for media in titles {
        let hit = match &db {
            Some(db) => cached_card(db, language_key(Some(language)), media).await,
            None => None,
        };
        found.push((media, hit));
    }

    found
}

async fn cached_card(db: &Store, language: &str, media: MediaRef) -> Option<CacheHit<CatalogItem>> {
    let id = media_cache_id(media.kind, media.id);
    let cached = db.get_json(CacheKey { language, kind: KIND_CARD, id: &id }).await;

    cached.unwrap_or_else(|error| {
        warn!(%error, "failed to read a cached tmdb card");
        None
    })
}

/// Like [`load_media`], but only what a tile shows.
pub(crate) async fn load_card(
    tmdb: TmdbCtx,
    media: MediaRef,
    db: Option<Arc<Store>>,
) -> Result<CatalogItem, cinebox_tmdb::Error> {
    let language = Some(tmdb.language);
    let fetched = fetch_catalog_item(tmdb.api()?, media.kind, media.id, language, &tmdb.net).await;
    let item = tmdb.note(fetched)?;

    if let Some(db) = db {
        let id = media_cache_id(media.kind, media.id);
        let key = CacheKey { language: language_key(language), kind: KIND_CARD, id: &id };
        let paths = poster_paths(slice::from_ref(&item));

        if let Err(error) = db.put_json(key, &item, &paths).await {
            warn!(%error, "failed to persist a tmdb card");
        }
    }

    Ok(item)
}

pub(crate) async fn load_person(
    tmdb: TmdbCtx,
    id: TmdbId,
    db: Option<Arc<Store>>,
) -> Result<Box<PersonDetails>, JobError> {
    let language = Some(tmdb.language);
    let fetched = fetch_person(tmdb.api()?, id, language, &tmdb.net).await;
    let mut details = tmdb.note(fetched)?;

    if let Some(db) = db {
        let lang = language_key(language);
        let cache_id = person_cache_id(id);
        let paths = details.image_paths();
        let saved = db.put_json(CacheKey { language: lang, kind: KIND_PERSON, id: &cache_id }, &details, &paths).await;

        if let Err(error) = saved {
            warn!(%error, "failed to persist person details");
        }
    }

    details.apply_typography();
    Ok(Box::new(details))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::db_block_on;
    use crate::title::plugin_card;

    fn film(id: u32, updated_at: i64) -> WatchedTitle {
        let item = CatalogItem {
            id: TmdbId::new(id),
            kind: MediaKind::Movie,
            title: format!("Film {id}"),
            year: None,
            vote: None,
            poster_path: None,
        };

        WatchedTitle { item, updated_at }
    }

    fn card(item: &str, updated_at: i64) -> WatchedCard {
        let card = plugin_card(item);

        WatchedCard { plugin: card.plugin.clone(), card: card.to_card(), updated_at }
    }

    fn entry(id: u32, section: Section) -> WatchHistoryEntry {
        let CatalogItem { id, kind, title, year, vote, poster_path } = film(id, 0).item;
        let (season, episode, episode_title) = (None, None, None);

        WatchHistoryEntry {
            kind,
            id,
            section,
            title,
            poster_path,
            year,
            vote,
            season,
            episode,
            episode_title,
            time: 60.0,
            duration: 600.0,
        }
    }

    fn shown(db: &Store, unsaved: Vec<TitleWrite>, section: Option<Section>) -> Vec<String> {
        let titles = db_block_on(watched_titles(db, unsaved, section)).unwrap();

        titles.into_iter().map(|title| title.item.title).collect()
    }

    #[test]
    fn what_is_on_its_way_to_the_disk_is_on_top_once() {
        let db = db_block_on(Store::memory()).unwrap();
        for (id, watched_at) in [(1, 100), (2, 200), (3, 32_000_000_000)] {
            db_block_on(db.import_watch_history(&entry(id, Section::Movies), "", watched_at)).unwrap();
        }
        let place = TitleWrite::SentPlace { hash: String::new(), file_id: 1, time: 1.0 };
        let again = TitleWrite::History { entry: entry(1, Section::Movies), hash: None };
        let new = TitleWrite::History { entry: entry(4, Section::Movies), hash: None };

        let shown = shown(&db, vec![again, place, new], None);

        assert_eq!(shown, ["Film 3", "Film 4", "Film 1", "Film 2"], "the third is from a server that is ahead");
    }

    #[test]
    fn a_title_on_its_way_without_a_place_keeps_its_name() {
        let db = db_block_on(Store::memory()).unwrap();
        db_block_on(db.upsert_watch_history(&entry(1, Section::Movies), None)).unwrap();
        let told = |id| WatchHistoryEntry { title: String::from("As a plugin tells"), ..entry(id, Section::Movies) };
        let writes = [told(1), told(2)].map(TitleWrite::HistoryWithoutPlace).to_vec();

        assert_eq!(shown(&db, writes, None), ["As a plugin tells", "Film 1"]);
    }

    #[test]
    fn a_hub_has_what_is_on_its_way_to_its_section() {
        let db = db_block_on(Store::memory()).unwrap();
        let films = [(1, Section::Movies), (2, Section::Cartoons)].map(|(id, section)| entry(id, section));
        let writes = films.map(|entry| TitleWrite::History { entry, hash: None }).to_vec();

        assert_eq!(shown(&db, writes, Some(Section::Movies)), ["Film 1"]);
    }

    fn names(watched: &[TitleCard]) -> Vec<&str> {
        let names = watched.iter().map(|card| match card {
            TitleCard::Tmdb(item) => item.title.as_str(),
            TitleCard::Plugin(card) => card.title.as_str(),
        });

        names.collect()
    }

    #[test]
    fn titles_and_cards_are_mixed_by_the_time_they_were_watched() {
        let films = vec![film(1, 40), film(2, 20), film(3, 20)];
        let cards = vec![card("a", 50), card("b", 20), card("c", 10)];

        let watched = last_watched(films, cards);

        assert_eq!(names(&watched), ["Card a", "Film 1", "Film 2", "Film 3", "Card b", "Card c"]);
    }

    #[test]
    fn a_row_with_cards_is_as_long_as_one_without() {
        let films = (0..20).map(|id| film(id, 100 - i64::from(id))).collect();
        let cards = (0..20).map(|id| card(&id.to_string(), 100 - id)).collect();

        let watched = last_watched(films, cards);

        assert_eq!(watched.len(), RECENT_ROW_LIMIT);
        assert_eq!(names(&watched)[..4], ["Film 0", "Card 0", "Film 1", "Card 1"]);
    }
}
