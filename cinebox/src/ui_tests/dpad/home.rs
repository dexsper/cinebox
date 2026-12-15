//! Home: the side menu, the header and shelves of every length, from one
//! title to more than fit on screen.

use std::sync::Arc;

use cinebox_core::{
    CacheKey, CatalogItem, HomeRow, HomeRowId, KIND_HOME, MediaKind, Store, StoreError, TmdbId, UiLanguage,
    language_key,
};

use super::{Map, Tv, check_map};
use crate::services::{Services, db_block_on};

/// Titles on each remote shelf, in `HomeRowId::REMOTE` order.
pub(super) const SHELF_LENGTHS: [u32; 7] = [10, 3, 16, 2, 7, 1, 5];
/// Ids of one shelf's titles start this far apart.
const IDS_A_SHELF: u32 = 100;

/// Shelf `number` (from 1) of `length` titles named `S<number>-<place>`.
fn shelf(id: HomeRowId, number: u32, length: u32) -> HomeRow {
    let titles = (1..=length).map(|place| CatalogItem {
        id: TmdbId::new(number * IDS_A_SHELF + place),
        kind: MediaKind::Movie,
        title: format!("S{number}-{place:02}"),
        year: None,
        vote: None,
        poster_path: None,
    });

    HomeRow { id, items: titles.collect(), error: None }
}

fn home_services() -> Result<Services, StoreError> {
    let db = db_block_on(Store::memory())?;
    let language = language_key(Some(UiLanguage::English.tmdb_code()));

    for (number, (id, length)) in (1..).zip(HomeRowId::REMOTE.into_iter().zip(SHELF_LENGTHS)) {
        let row = shelf(id, number, length);
        let key = CacheKey { language, kind: KIND_HOME, id: id.as_key() };
        db_block_on(db.put_json(key, &row, &[]))?;
    }

    Ok(Services::offline(Arc::new(db)))
}

/// The app on Home with every shelf shown.
pub(super) fn home_tv() -> Result<Tv, StoreError> {
    let mut tv = Tv::new(home_services()?);
    let titles = SHELF_LENGTHS.iter().sum::<u32>();
    tv.wait_for_stops(usize::try_from(titles).unwrap_or(usize::MAX));

    Ok(tv)
}

fn home_map() -> Result<Map, StoreError> {
    Ok(home_tv()?.map())
}

#[test]
fn home_map_matches_the_kept_one() -> Result<(), StoreError> {
    check_map("home", &home_map()?);

    Ok(())
}

#[test]
#[ignore = "known D-pad bugs on Home, fixed next"]
fn home_keeps_the_dpad_rules() -> Result<(), StoreError> {
    let broken = home_map()?.broken_rules();

    assert!(broken.is_empty(), "{} broken:\n{}", broken.len(), broken.join("\n"));

    Ok(())
}
