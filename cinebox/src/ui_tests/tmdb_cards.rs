//! TMDB cards in the whole app: read from its database and dropped when their settings change.

use std::sync::Arc;

use cinebox_core::{
    CacheKey, CatalogItem, KIND_CARD, MediaKind, Store, StoreError, TmdbId, UiLanguage, media_cache_id,
};

use super::dpad::Tv;
use super::sources::wait_until;
use super::support::put_tmdb_card;
use crate::app::nav::MediaRef;
use crate::services::{Services, db_block_on};

const MATRIX: MediaRef = MediaRef { kind: MediaKind::Movie, id: TmdbId::new(603) };

fn put_card(db: &Store, language: UiLanguage, title: &str) -> Result<(), StoreError> {
    let title = title.to_owned();
    let item = CatalogItem { id: MATRIX.id, kind: MATRIX.kind, title, year: Some(1999), vote: None, poster_path: None };

    put_tmdb_card(db, language, &item)
}

fn is_on_disk(db: &Store, language: UiLanguage) -> Result<bool, StoreError> {
    let id = media_cache_id(MATRIX.kind, MATRIX.id);
    let key = CacheKey { language: language.tmdb_code(), kind: KIND_CARD, id: &id };
    let hit = db_block_on(db.get_json::<CatalogItem>(key))?;

    Ok(hit.is_some())
}

fn title(tv: &mut Tv) -> Option<String> {
    tv.app().services_mut().tmdb_cards.visible(MATRIX).map(|item| item.title.clone())
}

/// The first title the card gets, drawn on every frame until then.
fn title_in_the_end(tv: &mut Tv) -> String {
    wait_until(tv, "the card to be read", |tv| title(tv).is_some());

    title(tv).unwrap()
}

#[test]
fn a_card_is_read_again_in_a_new_language() -> Result<(), StoreError> {
    let db = Arc::new(db_block_on(Store::memory())?);
    put_card(&db, UiLanguage::English, "The Matrix")?;
    put_card(&db, UiLanguage::Russian, "Матрица")?;
    let mut tv = Tv::new(Services::offline(db));
    tv.frame();
    assert_eq!(title_in_the_end(&mut tv), "The Matrix");

    tv.app().services_mut().settings.general.language = UiLanguage::Russian;
    tv.frame();

    assert_eq!(title(&mut tv), None);
    assert_eq!(title_in_the_end(&mut tv), "Матрица");

    Ok(())
}

#[test]
fn clearing_the_cache_clears_the_cards() -> Result<(), StoreError> {
    let db = Arc::new(db_block_on(Store::memory())?);
    put_card(&db, UiLanguage::English, "The Matrix")?;
    let mut tv = Tv::new(Services::offline(Arc::clone(&db)));
    tv.frame();
    title_in_the_end(&mut tv);

    tv.app().services_mut().clear_tmdb_cache();

    assert_eq!(title(&mut tv), None);
    assert!(!is_on_disk(&db, UiLanguage::English)?);

    Ok(())
}
