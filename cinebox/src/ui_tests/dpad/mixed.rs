//! Cards of plugins among the titles of TMDB on Home and in My lists: the whole app on a TV.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cinebox_core::{
    CatalogItem, ListStatus, MediaKind, RECENT_ROW_LIMIT, SecretString, Section, TmdbId, WatchHistoryEntry,
};
use cinebox_plugins::Registry;
use egui::Key;
use rust_i18n::t;

use super::Tv;
use super::plugins::{choose, go_to, place_of, wait_for};
use crate::app::nav::Screen;
use crate::screens::play::WatchCard;
use crate::services::plugins::Plugins;
use crate::services::watch_saves::{PluginWrite, TitleWrite, WatchSaves, WatchWrite};
use crate::services::{Services, db_block_on};
use crate::title::{plugin_card, plugin_title};
use crate::ui_tests::plugins::Folder;
use crate::ui_tests::sources;
use crate::ui_tests::support::open_plugins;

/// Later than anything that is watched while the tests run.
const FAR_AWAY: i64 = 32_000_000_000;

/// As many titles and as many cards make a row that goes on past the edge of the screen. Beside a shorter one the D-pad
/// goes further down, with cards or without.
const LONG_ROW: u32 = 10;

/// Far more than a read of the database takes.
const A_WHILE: Duration = Duration::from_secs(1);

fn film(id: u32) -> CatalogItem {
    let title = format!("Film {id}");

    CatalogItem { id: TmdbId::new(id), kind: MediaKind::Movie, title, year: None, vote: None, poster_path: None }
}

fn services(folder: &Folder) -> Services {
    let mut services = sources::services();
    services.plugins = Plugins::new(Some(folder.0.clone()));

    services
}

fn watched_film(id: u32) -> WatchHistoryEntry {
    let CatalogItem { id, kind, title, year, vote, poster_path } = film(id);

    WatchHistoryEntry {
        kind,
        id,
        section: Section::Movies,
        title,
        poster_path,
        year,
        vote,
        season: None,
        episode: None,
        episode_title: None,
        time: 60.0,
        duration: 600.0,
    }
}

/// Puts a film in the history as watched at that time, in unix seconds.
fn watch_film(services: &Services, id: u32, watched_at: i64) {
    let db = services.db.as_ref().unwrap();
    db_block_on(db.import_watch_history(&watched_film(id), "deadbeef", watched_at)).unwrap();
}

fn watch_card(registry: &Registry, item: &str) {
    let card = plugin_card(item);

    db_block_on(registry.note_watched(&card.plugin, &card.to_card())).unwrap();
}

fn let_time_pass(tv: &mut Tv) {
    let started_at = Instant::now();

    while started_at.elapsed() < A_WHILE {
        std::thread::sleep(Duration::from_millis(10));
        tv.frame();
    }
}

/// Marks films and cards in turn, so that the last one marked is a card.
fn mark(services: &mut Services, pairs: u32, status: ListStatus) {
    for id in 1..=pairs {
        let title = WatchCard::Tmdb { item: film(id), section: Section::Movies };
        services.library.set_status(&title, Some(status));
        services.library.set_status(&WatchCard::Plugin(Box::new(plugin_card(&id.to_string()))), Some(status));
    }
}

/// The names of the tiles on the shelf under `heading`.
fn shelf(tv: &Tv, heading: &str) -> Vec<String> {
    let names = tv.stops().into_iter().map(|stop| stop.name);
    let below = names.skip_while(|name| name != heading).skip(1);

    below.take_while(|name| name.starts_with("Film") || name.starts_with("Card")).collect()
}

fn open_lists(tv: &mut Tv) {
    choose(tv, &t!("rail.library"));
    tv.settle_fully();
}

#[test]
fn recently_watched_gets_its_cards_once_the_plugins_are_open() {
    let folder = Folder::new("mixed-late");
    let mut first_run = Tv::new(services(&folder));
    watch_card(&open_plugins(&mut first_run), "a");
    first_run.app().services_mut().close();
    drop(first_run);

    let services = services(&folder);
    watch_film(&services, 1, 1_000);
    watch_film(&services, 2, FAR_AWAY);
    let mut tv = Tv::new(services);
    wait_for(&mut tv, "Film 1");
    assert_eq!(shelf(&tv, &t!("home.recently_watched")), ["Film 2", "Film 1"]);

    open_plugins(&mut tv);
    wait_for(&mut tv, "Card a");

    assert_eq!(shelf(&tv, &t!("home.recently_watched")), ["Film 2", "Card a", "Film 1"]);
}

#[test]
fn a_card_comes_into_the_row_after_it_was_played() {
    let folder = Folder::new("mixed-played");
    let services = services(&folder);
    watch_film(&services, 1, 1_000);
    let mut tv = Tv::new(services);
    let registry = open_plugins(&mut tv);
    wait_for(&mut tv, "Film 1");

    watch_card(&registry, "a");
    tv.app().services_mut().mark_watched(plugin_title("a"));
    wait_for(&mut tv, "Card a");

    assert_eq!(shelf(&tv, &t!("home.recently_watched")), ["Card a", "Film 1"]);
}

/// Home while the disk does not have `write` yet, and then again when it does.
fn home_with_a_slow_disk(folder: &Folder, write: WatchWrite) -> Tv {
    let mut services = services(folder);
    let saves = WatchSaves::stuck_at(write);
    services.watch_saves = saves.clone();
    let mut tv = Tv::new(services);
    let registry = open_plugins(&mut tv);
    let db = Arc::clone(tv.app().services_mut().db.as_ref().unwrap());

    wait_for(&mut tv, &t!("home.recently_watched"));
    assert!(place_of(&tv, "Dune").is_some(), "the rest of Home does not wait for it");
    assert_eq!(db_block_on(db.watched_titles(5, None)).unwrap(), [], "the disk does not have it yet");
    assert_eq!(db_block_on(registry.watched_cards(5)).unwrap(), [], "the disk does not have it yet");

    saves.go_on(&db, &registry);
    db_block_on(saves.finish());
    tv.app().services_mut().mark_watched(plugin_title("other"));
    tv.frame();
    assert!(place_of(&tv, "Dune").is_none(), "it is read again");
    wait_for(&mut tv, "Dune");

    tv
}

#[test]
fn a_film_that_the_disk_was_slow_to_take_is_in_the_row() {
    let folder = Folder::new("mixed-slow-film");
    let write = TitleWrite::History { entry: watched_film(1), hash: None };

    let mut tv = home_with_a_slow_disk(&folder, WatchWrite::Title(write));

    wait_for(&mut tv, "Film 1");
}

#[test]
fn a_card_that_the_disk_was_slow_to_take_is_in_the_row() {
    let folder = Folder::new("mixed-slow-card");
    let write = PluginWrite::History(plugin_card("a"));

    let mut tv = home_with_a_slow_disk(&folder, WatchWrite::Plugin(write));

    assert!(place_of(&tv, "Dune").is_some(), "the rest of Home does not wait for it");
    wait_for(&mut tv, "Card a");
}

/// A write of a place that the disk has no time for, as while pictures of TMDB are cleaned up.
#[test]
fn the_titles_on_home_do_not_wait_for_a_write_of_the_history() {
    let mut services = sources::services();
    let write = TitleWrite::SentPlace { hash: String::from("deadbeef"), file_id: 1, time: 1.0 };
    services.watch_saves = WatchSaves::stuck_at(WatchWrite::Title(write));
    let mut tv = Tv::new(services);

    let_time_pass(&mut tv);

    assert!(place_of(&tv, "Dune").is_some(), "Home shows nothing but a spinner");
}

#[test]
fn a_film_on_its_way_to_the_disk_is_before_the_others() {
    let mut services = sources::services();
    watch_film(&services, 1, 1_000);
    watch_film(&services, 2, 2_000);
    let write = TitleWrite::History { entry: watched_film(1), hash: None };
    services.watch_saves = WatchSaves::stuck_at(WatchWrite::Title(write));
    let mut tv = Tv::new(services);

    wait_for(&mut tv, "Film 1");

    assert_eq!(shelf(&tv, &t!("home.recently_watched")), ["Film 1", "Film 2"]);
}

#[test]
fn a_card_alone_makes_the_row_and_the_page_behind_its_heading() {
    let folder = Folder::new("mixed-alone");
    let mut tv = Tv::new(services(&folder));
    let registry = open_plugins(&mut tv);
    watch_card(&registry, "a");
    tv.app().services_mut().mark_watched(plugin_title("a"));
    wait_for(&mut tv, "Card a");

    choose(&mut tv, &t!("home.recently_watched"));
    tv.settle_fully();

    assert!(matches!(tv.app().screen(), Screen::Category { .. }));
    assert!(place_of(&tv, "Card a").is_some());
}

#[test]
fn the_shelves_of_the_lists_mix_both_and_are_no_longer_than_before() {
    let folder = Folder::new("mixed-lists");
    let pairs = u32::try_from(RECENT_ROW_LIMIT).unwrap();

    for (status, heading) in [(ListStatus::Watching, "home.watching"), (ListStatus::Planned, "home.planned")] {
        let mut services = services(&folder);
        mark(&mut services, pairs, status);
        let mut tv = Tv::new(services);
        wait_for(&mut tv, "Dune");

        let shelf = shelf(&tv, &crate::i18n::tr(heading));

        assert_eq!(shelf.len(), RECENT_ROW_LIMIT, "{status:?}");
        assert_eq!(shelf[..4], ["Card 20", "Film 20", "Card 19", "Film 19"], "{status:?}");
    }
}

#[test]
fn home_with_cards_keeps_the_dpad_rules() {
    let folder = Folder::new("mixed-home-map");
    let mut services = services(&folder);
    mark(&mut services, LONG_ROW, ListStatus::Watching);
    let mut tv = Tv::new(services);
    let registry = open_plugins(&mut tv);

    for number in 0..LONG_ROW {
        watch_film(tv.app().services_mut(), 100 + number, 1_000);
        watch_card(&registry, &format!("watched {number}"));
    }

    tv.app().services_mut().mark_watched(plugin_title("a"));
    wait_for(&mut tv, "Card watched 0");

    let broken = tv.map().broken_rules();

    assert!(broken.is_empty(), "{} broken:\n{}", broken.len(), broken.join("\n"));
}

#[test]
fn my_lists_with_cards_keep_the_dpad_rules() {
    let folder = Folder::new("mixed-lists-map");
    let mut services = services(&folder);
    mark(&mut services, LONG_ROW, ListStatus::Watching);
    let mut tv = Tv::new(services);
    open_lists(&mut tv);
    assert!(place_of(&tv, "test.films").is_some());

    let mut broken = tv.map().broken_rules();

    // No list is so far to the right that it is under this button, with cards or without.
    broken.retain(|rule| !rule.starts_with("Settings down"));
    assert!(broken.is_empty(), "{} broken:\n{}", broken.len(), broken.join("\n"));
}

#[test]
fn a_picked_plugin_keeps_the_dpad_and_leads_to_its_cards() {
    let folder = Folder::new("mixed-pick");
    let mut services = services(&folder);
    mark(&mut services, 3, ListStatus::Watching);
    let mut tv = Tv::new(services);
    open_lists(&mut tv);
    go_to(&mut tv, Key::ArrowRight, "Card 3");
    tv.press(Key::ArrowUp);
    go_to(&mut tv, Key::ArrowRight, "test.films");

    tv.press(Key::Enter);

    assert_eq!(tv.focused_name(), "test.films");
    assert!(place_of(&tv, "Film 3").is_none());

    tv.press(Key::ArrowDown);

    let landed = tv.focused_name();
    assert!(landed.starts_with("Card"), "{landed}");
}

#[test]
fn without_a_key_my_lists_have_their_titles_and_cards() {
    let folder = Folder::new("mixed-no-key");
    let mut services = services(&folder);
    services.settings.tmdb.api_key = SecretString::default();
    mark(&mut services, 1, ListStatus::Watching);
    let mut tv = Tv::new(services);
    wait_for(&mut tv, &t!("gate.tmdb_open_settings"));
    assert!(place_of(&tv, "Card 1").is_none(), "Home waits for the key");

    open_lists(&mut tv);

    assert!(place_of(&tv, "Card 1").is_some());
    assert!(place_of(&tv, "Film 1").is_some());
}
