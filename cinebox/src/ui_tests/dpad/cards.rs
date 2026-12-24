//! Cards of plugins on a TV and on a phone: at once to the player, or through the page of the card and its sources.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cinebox_core::{CatalogItem, LibraryMark, ListStatus, Section, Store, TorrentPlaybackPrefs, WatchKey};
use cinebox_plugins::{
    Card, CardId, CardPlay, CardShape, FileKey, Origin, PluginId, Position, Poster, Registry, ReleaseKey, SourceId,
    TitleKind,
};
use egui::{Key, Vec2};
use egui_kittest::kittest::Queryable;
use rust_i18n::t;

use super::Tv;
use super::plugins::{choose, go_to, place_of, stop_at, wait_for};
use crate::app::nav::{NavAction, Screen};
use crate::platform::Profile;
use crate::screens::play::WatchCard;
use crate::services::plugins::{Change, change};
use crate::services::{Services, db_block_on};
use crate::title::{TitleRef, plugin_title};
use crate::ui_tests::plugins::Folder;
use crate::ui_tests::sources::{FakePlayer, install_plugin, is_painted, services, start, wait_until};
use crate::ui_tests::support::{Device, PHONE, PHONE_ON_ITS_SIDE};
use crate::ui_tests::tv::DUNE;

const PLUGIN: &str = "com.example.cinema";

/// Far more than a read of the database takes.
const A_WHILE: Duration = Duration::from_secs(1);

const HD: &str = r#"
hd: {
  title: "Example HD",
  match: (title) => title.id === "news" && title.tmdbId === undefined ? { data: { page: 7 } } : false,
  releases: () => [{ id: "dub", title: "Dubbed" }, { id: "sub", title: "Subtitled" }],
  files: () => [{ id: "one", title: "Part one" }, { id: "two", title: "Part two" }],
  stream: (file) => ({ url: `https://cdn.example.com/${file.id}.mp4` }),
},"#;

const SD: &str = r#"
sd: {
  title: "Example SD",
  match: () => false,
  releases: () => [],
  files: () => [],
  stream: () => ({ url: "https://cdn.example.com/none.mp4" }),
},"#;

/// Plays, but lists no releases.
const LIVE: &str = r#"
live: {
  title: "Live",
  match: () => false,
  screen: () => null,
  files: () => [],
  stream: (file) => ({ url: `https://cdn.example.com/${file.id}.mp4` }),
},"#;

const SLOW: &str = r#"
live: {
  title: "Live",
  match: () => false,
  screen: () => null,
  files: () => [],
  stream: async (file) => {
    await new Promise((done) => setTimeout(done, 300));

    return { url: `https://cdn.example.com/${file.id}.mp4` };
  },
},"#;

/// What it plays has no end.
const CHANNEL: &str = r#"
live: {
  title: "Live",
  match: () => false,
  screen: () => null,
  files: () => [],
  stream: (file) => ({ url: `https://cdn.example.com/${file.id}.m3u8`, live: true }),
},"#;

/// The app on Home with one plugin. The plugin is removed with its folder.
pub(super) struct Cards {
    pub(super) tv: Tv,
    pub(super) player: Arc<FakePlayer>,
    _folder: Folder,
}

impl Cards {
    fn with_sources(name: &str, sources: &str) -> Self {
        Self::on(Profile::tv(), super::SCREEN, name, &only_sources(sources), services())
    }

    pub(super) fn on(profile: Profile, size: Vec2, name: &str, extensions: &str, services: Services) -> Self {
        let device = |ready| Tv::on(ready, profile, size);
        let (mut tv, player, folder) = start(name, &code(extensions), services, device);
        tv.settle();

        Self { tv, player, _folder: folder }
    }

    fn registry(&mut self) -> Arc<Registry> {
        Arc::clone(self.tv.app().services_mut().plugins.registry().unwrap())
    }

    fn database(&mut self) -> Arc<Store> {
        Arc::clone(self.tv.app().services_mut().db.as_ref().unwrap())
    }

    pub(super) fn change(&mut self, change_to: Change) {
        let registry = self.registry();
        db_block_on(change(registry, change_to)).unwrap();
        self.tv.settle();
    }

    /// `card` as the plugin that is installed now gives it.
    pub(super) fn given(&mut self, card: Card) -> Card {
        let installed = self.registry().plugin(&plugin_id()).unwrap();

        Card { origin: installed.origin(), ..card }
    }

    fn open(&mut self, card: Card) {
        let card = self.given(card);
        self.open_of(PLUGIN, card);
    }

    fn open_of(&mut self, plugin: &str, card: Card) {
        self.begin_to_open(plugin, card);
        self.tv.settle();
    }

    /// Shows the first frame of what opens, before anything has loaded.
    fn begin_to_open(&mut self, plugin: &str, card: Card) {
        let plugin = PluginId::parse(plugin).unwrap();
        let ctx = self.tv.harness.ctx.clone();
        self.tv.app().act(NavAction::OpenCard { plugin, card: Box::new(card) }, &ctx);
        self.tv.frame();
    }

    /// Plays `card` for a moment and comes back.
    fn glance_at(&mut self, card: Card) {
        let number = self.player.links().len() + 1;
        self.open(card);
        let player = Arc::clone(&self.player);
        wait_until(&mut self.tv, "the player", |_| player.links().len() == number);
        self.player.run_to(5.0, 3_600.0);

        self.tv.back();
    }

    /// Waits until the disk has everything that was watched.
    fn finish_saving(&mut self) {
        db_block_on(self.tv.app().services_mut().watch_saves.finish());
    }

    /// The history of plugins once everything has got there.
    fn watched_cards(&mut self) -> Vec<Card> {
        self.finish_saving();
        let watched = db_block_on(self.registry().watched_cards(5)).unwrap();

        watched.into_iter().map(|watched| watched.card).collect()
    }

    fn watched(&mut self) -> Vec<CardId> {
        self.watched_cards().into_iter().map(|card| card.id).collect()
    }

    pub(super) fn wait_for_player(&mut self) {
        let player = Arc::clone(&self.player);
        wait_until(&mut self.tv, "the player", |_| !player.links().is_empty());
        self.tv.settle();
    }
}

fn only_sources(sources: &str) -> String {
    format!("sources: {{ {sources} }},")
}

pub(super) fn code(extensions: &str) -> String {
    format!(
        "import {{ definePlugin, tmdb }} from 'cinebox';
        export default definePlugin({{
          id: '{PLUGIN}', name: 'Cinema', version: '1.0.0', api: 1, hosts: [],
          extensions: {{ {extensions} }},
        }});"
    )
}

pub(super) fn plugin_id() -> PluginId {
    PluginId::parse(PLUGIN).unwrap()
}

pub(super) fn news() -> Card {
    Card {
        id: CardId::Own(String::from("news")),
        title: Some(String::from("Evening news")),
        poster: None,
        shape: CardShape::Poster,
        note: Some(String::from("Every day at nine")),
        play: None,
        origin: Origin::default(),
    }
}

pub(super) fn live_play() -> CardPlay {
    let file = serde_json::from_value(serde_json::json!({ "id": "air", "title": "On air" })).unwrap();

    CardPlay { source: String::from("live"), file }
}

fn live_news() -> Card {
    Card { play: Some(live_play()), ..news() }
}

fn live_dune() -> Card {
    let id = CardId::Tmdb { kind: TitleKind::Movie, id: DUNE.id.get() };

    Card { id, title: Some(String::from("Dune of the plugin")), ..live_news() }
}

fn dune_mark(cards: &mut Cards) -> Option<(String, Section)> {
    let WatchCard::Tmdb { item, section } = cards.tv.app().services_mut().library.card(DUNE)? else { return None };

    Some((item.title.clone(), *section))
}

pub(super) fn is_player(screen: Screen) -> bool {
    matches!(screen, Screen::PluginPlayer { .. })
}

pub(super) fn is_page(screen: Screen) -> bool {
    matches!(screen, Screen::PluginPage { .. })
}

fn is_source(screen: Screen) -> bool {
    matches!(screen, Screen::PluginSource { .. })
}

#[test]
fn a_card_that_plays_goes_to_the_player_and_back_to_its_place() {
    let mut cards = Cards::with_sources("cards-play", LIVE);
    wait_for(&mut cards.tv, "Dune");
    let tile = stop_at(&cards.tv, "Dune").unwrap();
    cards.tv.focus_on(tile);

    cards.open(live_news());
    let opened = cards.tv.app().screen();
    cards.wait_for_player();
    cards.tv.back();

    assert!(is_player(opened), "{opened:?}");
    assert_eq!(cards.player.links(), ["https://cdn.example.com/air.mp4"]);
    assert_eq!(cards.tv.app().screen(), Screen::Home);
    assert_eq!(cards.tv.focused(), Some(tile));
}

#[test]
fn a_card_that_was_played_is_in_the_history_of_plugins() {
    let mut cards = Cards::with_sources("cards-history", LIVE);
    cards.open(live_news());
    cards.wait_for_player();
    cards.player.run_to(90.0, 3_600.0);
    cards.tv.settle();

    cards.tv.back();

    let registry = cards.registry();
    let is_kept = |_: &mut Tv| !db_block_on(registry.watched_cards(5)).unwrap().is_empty();
    wait_until(&mut cards.tv, "the card in the history", is_kept);
    assert_eq!(db_block_on(registry.watched_cards(5)).unwrap()[0].card, cards.given(live_news()));
    assert_eq!(db_block_on(cards.database().watched_keys()).unwrap(), []);
}

#[test]
fn leaving_the_player_early_plays_nothing() {
    let mut cards = Cards::with_sources("cards-leave", SLOW);
    cards.open(live_news());

    cards.tv.back();
    std::thread::sleep(Duration::from_millis(500));
    cards.tv.settle();

    assert_eq!(cards.tv.app().screen(), Screen::Home);
    assert_eq!(cards.player.links(), Vec::<String>::new());
}

#[test]
fn the_only_source_opens_without_a_question() {
    let mut cards = Cards::with_sources("cards-one", HD);
    cards.open(news());
    let opened = cards.tv.app().screen();

    choose(&mut cards.tv, &t!("media.watch"));
    let after_watch = cards.tv.app().screen();
    wait_for(&mut cards.tv, "Dubbed");
    choose(&mut cards.tv, "Subtitled");
    choose(&mut cards.tv, "Part two");
    cards.wait_for_player();

    assert!(is_page(opened), "{opened:?}");
    assert!(is_source(after_watch), "{after_watch:?}");
    assert_eq!(cards.player.links(), ["https://cdn.example.com/two.mp4"]);
}

#[test]
fn back_goes_from_the_player_to_the_card_step_by_step() {
    let mut cards = Cards::with_sources("cards-back", HD);
    wait_for(&mut cards.tv, "Dune");
    let tile = stop_at(&cards.tv, "Dune").unwrap();
    cards.tv.focus_on(tile);
    cards.open(news());
    choose(&mut cards.tv, &t!("media.watch"));
    choose(&mut cards.tv, "Dubbed");
    choose(&mut cards.tv, "Part one");
    cards.wait_for_player();
    let tv = &mut cards.tv;

    tv.back();
    let after_player = tv.app().screen();
    wait_for(tv, "Part one");
    tv.back();
    wait_until(tv, "the files to close", |tv| place_of(tv, "Part one").is_none());
    let after_files = tv.app().screen();
    tv.back();
    wait_for(tv, &t!("media.watch"));
    let after_releases = tv.app().screen();
    let on_page = tv.focused();
    let watch = stop_at(tv, &t!("media.watch"));
    tv.back();

    assert!(is_source(after_player), "{after_player:?}");
    assert!(is_source(after_files), "{after_files:?}");
    assert!(is_page(after_releases), "{after_releases:?}");
    assert_eq!(on_page, watch);
    assert_eq!(tv.app().screen(), Screen::Home);
    assert_eq!(tv.focused(), Some(tile));
}

#[test]
fn several_sources_are_offered_without_the_torrents() {
    let mut cards = Cards::with_sources("cards-several", &format!("{SD}{HD}"));
    cards.open(news());
    let tv = &mut cards.tv;

    choose(tv, &t!("media.watch"));
    wait_for(tv, &t!("sources.title"));
    wait_until(tv, "the source to be found", |tv| is_painted(tv, &t!("sources.found")));
    tv.settle();
    let focused = tv.focused();
    let first = stop_at(tv, "Example SD");
    let torrents = place_of(tv, &t!("sources.torrents"));
    choose(tv, "Example HD");
    wait_for(tv, "Dubbed");

    assert_eq!(focused, first, "nothing was chosen before, so the first row has the focus");
    assert_eq!(torrents, None);
    assert!(is_source(tv.app().screen()));
}

#[test]
fn a_source_without_the_card_says_so() {
    let mut cards = Cards::with_sources("cards-missing", SD);
    cards.open(news());

    choose(&mut cards.tv, &t!("media.watch"));

    wait_for(&mut cards.tv, &t!("sources.no_title"));
}

#[test]
fn a_card_resumes_where_it_was_left() {
    let mut cards = Cards::with_sources("cards-resume", LIVE);
    let source = SourceId { plugin: plugin_id(), source: String::from("live") };
    let card = format!("plugin:{PLUGIN}:news");
    let key = FileKey { source, card, file: String::from("air") };
    let place = Position { time: Duration::from_mins(5), duration: Duration::from_hours(1) };
    db_block_on(cards.registry().set_position(&key, place)).unwrap();

    cards.open(live_news());
    cards.wait_for_player();

    assert_eq!(cards.player.places(), [300.0]);
}

#[test]
fn a_card_opened_again_resumes_from_the_last_playback() {
    let mut cards = Cards::with_sources("cards-again", LIVE);
    cards.open(live_news());
    cards.wait_for_player();
    cards.player.run_to(90.0, 3_600.0);
    cards.tv.settle();
    cards.tv.back();

    cards.open(live_news());
    let player = Arc::clone(&cards.player);
    wait_until(&mut cards.tv, "the second playback", |_| player.places().len() == 2);

    assert_eq!(cards.player.places(), [0.0, 90.0]);
}

#[test]
fn a_card_plays_the_way_that_was_chosen_for_it() {
    let mut cards = Cards::with_sources("cards-prefs", LIVE);
    let source = SourceId { plugin: plugin_id(), source: String::from("live") };
    let card = format!("plugin:{PLUGIN}:news");
    let key = ReleaseKey { source, card, release: String::from("air") };
    let chosen = TorrentPlaybackPrefs { speed: 1.5, ..TorrentPlaybackPrefs::default() };
    let stored = serde_json::to_string(&chosen).unwrap();
    db_block_on(cards.registry().set_playback_prefs(&key, &stored)).unwrap();

    cards.open(live_news());
    cards.wait_for_player();

    assert!((cards.player.speed() - chosen.speed).abs() < f64::EPSILON);
}

#[test]
fn a_card_left_at_once_is_on_home() {
    let mut cards = Cards::with_sources("cards-glance", LIVE);
    wait_for(&mut cards.tv, "Dune");

    cards.glance_at(live_news());

    wait_for(&mut cards.tv, &t!("home.recently_watched"));
}

/// The write and the read as they really meet, so it takes more than one try.
#[test]
fn a_card_left_at_once_is_on_the_shelf() {
    let mut missing = Vec::new();

    for number in 0..5 {
        let mut cards = Cards::with_sources(&format!("cards-short-{number}"), LIVE);
        wait_for(&mut cards.tv, "Dune");
        cards.glance_at(live_news());

        let started_at = Instant::now();
        while started_at.elapsed() < A_WHILE {
            std::thread::sleep(Duration::from_millis(10));
            cards.tv.frame();
        }

        if place_of(&cards.tv, &t!("home.recently_watched")).is_none() {
            missing.push(number);
        }

        cards.tv.app().services_mut().mark_watched(plugin_title("other"));
        wait_for(&mut cards.tv, &t!("home.recently_watched"));
    }

    assert!(missing.is_empty(), "in the history, but not on Home, in {} of 5 runs", missing.len());
}

#[test]
fn a_channel_that_was_watched_is_in_the_history_and_on_home() {
    let mut cards = Cards::with_sources("cards-channel-home", CHANNEL);
    cards.open(live_news());
    cards.wait_for_player();
    cards.player.run_to(90.0, 3_600.0);
    cards.tv.settle();

    cards.tv.back();
    wait_for(&mut cards.tv, &t!("home.recently_watched"));

    assert_eq!(cards.watched().len(), 1);
}

#[test]
fn a_title_of_tmdb_left_at_once_is_on_home() {
    let mut cards = Cards::with_sources("cards-tmdb-glance", LIVE);
    wait_for(&mut cards.tv, "Dune");

    cards.glance_at(live_dune());

    wait_for(&mut cards.tv, &t!("home.recently_watched"));
}

#[test]
fn a_channel_is_on_home_and_starts_from_now_every_time() {
    let mut cards = Cards::with_sources("cards-channel", CHANNEL);
    wait_for(&mut cards.tv, "Dune");

    cards.glance_at(live_news());
    wait_for(&mut cards.tv, &t!("home.recently_watched"));
    cards.glance_at(live_news());

    let watched = cards.watched();
    let card = format!("plugin:{PLUGIN}:news");
    let source = SourceId { plugin: plugin_id(), source: String::from("live") };
    let places = db_block_on(cards.registry().positions(&source, &card)).unwrap();
    let mark = cards.tv.app().services_mut().library_mark(TitleRef::of_card(&plugin_id(), &news().id));
    assert_eq!(watched, [news().id]);
    assert!(places.is_empty(), "{places:?}");
    assert_eq!(cards.player.places(), [0.0, 0.0]);
    assert_eq!(mark, LibraryMark::default());
}

#[test]
fn a_channel_that_is_watched_again_goes_to_the_front() {
    let mut cards = Cards::with_sources("cards-channels", CHANNEL);
    let sport = Card { id: CardId::Own(String::from("sport")), ..live_news() };

    cards.glance_at(live_news());
    cards.glance_at(sport.clone());
    let before = cards.watched();
    cards.glance_at(live_news());

    assert_eq!(before, [sport.id.clone(), news().id]);
    assert_eq!(cards.watched(), [news().id, sport.id]);
}

/// A channel with a token wherever its plugin can put one.
fn channel_with_token() -> Card {
    let file = serde_json::json!({ "id": "air", "title": "On air", "token": "hunter2" });
    let play = CardPlay { file: serde_json::from_value(file).unwrap(), ..live_play() };

    Card { poster: Poster::parse("https://cdn.example.com/news.jpg?token=hunter2"), play: Some(play), ..news() }
}

/// The same plugin removed and installed again, which knows nothing of the cards from before.
fn install_again(cards: &mut Cards) {
    cards.change(Change::Remove(plugin_id()));
    install_plugin(&mut cards.tv, &code(&only_sources(CHANNEL)));
    cards.tv.settle();
}

/// The channel is still in the history, but nothing of it leads to its server.
fn check_only_the_tile_is_left(cards: &mut Cards) {
    let kept = cards.watched_cards();
    let [channel] = kept.as_slice() else { panic!("{kept:?}") };
    assert_eq!(channel.title.as_deref(), Some("Evening news"));
    assert_eq!(channel.play, None);
    assert_eq!(channel.poster.as_ref().unwrap().link(), None);

    choose(&mut cards.tv, "Evening news");
    assert!(is_page(cards.tv.app().screen()), "it does not play");
}

#[test]
fn a_channel_that_was_watched_does_not_play_with_another_installation() {
    let mut cards = Cards::with_sources("cards-channel-again", CHANNEL);
    cards.glance_at(channel_with_token());
    let [before] = cards.watched_cards().try_into().unwrap();
    wait_for(&mut cards.tv, "Evening news");

    install_again(&mut cards);

    assert!(before.play.is_some());
    check_only_the_tile_is_left(&mut cards);
}

#[test]
fn a_channel_that_plays_over_an_installation_brings_nothing_back() {
    let mut cards = Cards::with_sources("cards-channel-over", CHANNEL);
    cards.open(channel_with_token());
    cards.wait_for_player();
    cards.player.run_to(5.0, 0.0);
    cards.tv.settle();

    install_again(&mut cards);
    let while_playing = cards.tv.app().screen();
    cards.tv.back();

    assert!(is_player(while_playing), "{while_playing:?}");
    wait_for(&mut cards.tv, "Evening news");
    check_only_the_tile_is_left(&mut cards);
}

#[test]
fn a_channel_that_never_started_is_not_in_the_history() {
    let mut cards = Cards::with_sources("cards-dead-channel", CHANNEL);
    cards.open(live_news());
    cards.wait_for_player();

    cards.tv.back();

    assert_eq!(cards.watched(), []);
    assert_eq!(place_of(&cards.tv, &t!("home.recently_watched")), None);
}

#[test]
fn a_title_of_tmdb_resumes_where_torrents_left_it() {
    let mut cards = Cards::with_sources("cards-tmdb-resume", LIVE);
    let film = WatchKey { kind: DUNE.kind, id: DUNE.id, season: None, episode: None };
    db_block_on(cards.database().upsert_watch_timeline(film, 600.0, 9_300.0)).unwrap();

    cards.open(live_dune());
    cards.wait_for_player();

    assert_eq!(cards.tv.app().screen(), Screen::Player { kind: DUNE.kind, id: DUNE.id });
    assert_eq!(cards.player.places(), [600.0]);
}

#[test]
fn a_title_of_tmdb_is_kept_as_tmdb_has_it() {
    let mut cards = Cards::with_sources("cards-tmdb", LIVE);
    cards.open(live_dune());
    cards.wait_for_player();

    cards.player.run_to(90.0, 9_300.0);
    cards.tv.settle();
    cards.tv.back();
    cards.finish_saving();

    let watched = db_block_on(cards.database().watched_keys()).unwrap();
    assert_eq!(watched, [(DUNE.kind, DUNE.id)]);
    assert_eq!(dune_mark(&mut cards), Some((String::from("Dune"), Section::Movies)));
}

#[test]
fn a_title_plays_when_tmdb_cannot_be_asked() {
    let mut services = Services::test_with_db(db_block_on(Store::memory()).unwrap().into());
    services.settings.general.onboarded = true;
    let mut cards = Cards::on(Profile::tv(), super::SCREEN, "cards-no-key", &only_sources(LIVE), services);

    cards.open(live_dune());
    cards.wait_for_player();
    cards.player.run_to(90.0, 9_300.0);
    cards.tv.settle();
    cards.tv.back();

    assert_eq!(cards.player.links().len(), 1);
    assert_eq!(dune_mark(&mut cards), Some((String::from("Dune of the plugin"), Section::Movies)));
}

#[test]
fn a_card_is_put_on_a_list_from_its_page() {
    let mut cards = Cards::with_sources("cards-lists", HD);
    cards.open(news());

    choose(&mut cards.tv, &t!("library.add"));
    choose(&mut cards.tv, &crate::i18n::list_status_label(ListStatus::Planned));

    let registry = cards.registry();
    let is_kept = |_: &mut Tv| !db_block_on(registry.listed_cards()).unwrap().is_empty();
    wait_until(&mut cards.tv, "the mark to be saved", is_kept);
    let kept = db_block_on(registry.listed_cards()).unwrap().remove(0);
    assert_eq!(kept.card, news());
    assert_eq!(kept.mark.status.as_deref(), Some(ListStatus::Planned.as_key()));
}

#[test]
fn back_closes_the_lists_before_the_page() {
    let mut cards = Cards::with_sources("cards-lists-back", HD);
    cards.open(news());
    choose(&mut cards.tv, &t!("library.add"));
    let planned = crate::i18n::list_status_label(ListStatus::Planned);
    wait_for(&mut cards.tv, &planned);

    cards.tv.back();

    assert_eq!(place_of(&cards.tv, &planned), None);
    assert!(is_page(cards.tv.app().screen()));
}

#[test]
fn the_page_offers_watch_again_once_the_plugin_is_turned_on() {
    let mut cards = Cards::with_sources("cards-off", LIVE);
    cards.change(Change::TurnOff(plugin_id()));

    cards.open(live_news());
    let opened = cards.tv.app().screen();
    wait_for(&mut cards.tv, &t!("error.plugin_off"));
    let watch = place_of(&cards.tv, &t!("media.watch"));
    cards.change(Change::TurnOn(plugin_id()));

    wait_for(&mut cards.tv, &t!("media.watch"));
    assert!(is_page(opened), "{opened:?}");
    assert_eq!(watch, None);
}

#[test]
fn a_card_played_from_its_page_returns_there() {
    let mut cards = Cards::with_sources("cards-from-page", LIVE);
    cards.change(Change::TurnOff(plugin_id()));
    cards.open(live_news());
    cards.change(Change::TurnOn(plugin_id()));
    choose(&mut cards.tv, &t!("media.watch"));
    cards.wait_for_player();

    cards.tv.back();

    wait_for(&mut cards.tv, &t!("media.watch"));
    assert_eq!(cards.player.links(), ["https://cdn.example.com/air.mp4"]);
    assert!(is_page(cards.tv.app().screen()));
    assert_eq!(cards.tv.focused(), stop_at(&cards.tv, &t!("media.watch")));
}

#[test]
fn the_page_of_a_card_whose_plugin_is_gone_leads_to_the_plugins() {
    let mut cards = Cards::with_sources("cards-gone", HD);

    cards.open_of("com.example.gone", live_news());
    wait_for(&mut cards.tv, &t!("card.not_installed"));
    let watch = place_of(&cards.tv, &t!("media.watch"));
    let lists = stop_at(&cards.tv, &t!("library.add"));
    choose(&mut cards.tv, &t!("common.open_settings"));

    wait_for(&mut cards.tv, &t!("plugins.add_link"));
    assert_eq!(watch, None);
    assert!(lists.is_some(), "the card can still be marked");
}

#[test]
fn a_plugin_without_sources_has_nothing_to_watch() {
    let mut cards = Cards::with_sources("cards-no-sources", LIVE);

    cards.open(news());

    wait_for(&mut cards.tv, &t!("card.no_sources"));
    assert_eq!(place_of(&cards.tv, &t!("media.watch")), None);
}

#[test]
fn a_title_of_tmdb_whose_plugin_is_off_opens_our_page() {
    let mut cards = Cards::with_sources("cards-tmdb-off", LIVE);
    cards.change(Change::TurnOff(plugin_id()));

    cards.open(live_dune());

    assert_eq!(cards.tv.app().screen(), Screen::Media { kind: DUNE.kind, id: DUNE.id });
}

#[test]
fn a_title_of_tmdb_that_the_plugin_does_not_play_opens_our_page() {
    let mut cards = Cards::with_sources("cards-ours", HD);

    cards.begin_to_open(PLUGIN, Card { play: None, ..live_dune() });

    assert_eq!(cards.tv.app().screen(), Screen::Media { kind: DUNE.kind, id: DUNE.id });
    assert!(is_painted(&cards.tv, "Dune of the plugin"), "nothing better is known yet");
}

#[test]
fn our_page_begins_with_what_the_list_of_the_user_says() {
    let mut cards = Cards::with_sources("cards-ours-listed", HD);
    let title = String::from("Dune of the user");
    let item = CatalogItem { id: DUNE.id, kind: DUNE.kind, title, year: None, vote: None, poster_path: None };
    let mark = WatchCard::Tmdb { item, section: Section::Movies };
    cards.tv.app().services_mut().library.set_liked(&mark, true);

    cards.begin_to_open(PLUGIN, Card { play: None, ..live_dune() });

    assert!(is_painted(&cards.tv, "Dune of the user"));
}

#[test]
fn turning_the_plugin_off_leaves_the_releases_for_the_card() {
    let mut cards = Cards::with_sources("cards-lost", HD);
    cards.open(news());
    choose(&mut cards.tv, &t!("media.watch"));
    wait_for(&mut cards.tv, "Dubbed");

    cards.change(Change::TurnOff(plugin_id()));

    wait_for(&mut cards.tv, &t!("error.plugin_off"));
    assert!(is_page(cards.tv.app().screen()));
}

#[test]
fn the_remote_reaches_every_button_of_the_page() {
    let mut cards = Cards::with_sources("cards-remote", HD);
    cards.open(news());
    let tv = &mut cards.tv;
    wait_for(tv, &t!("media.watch"));

    go_to(tv, Key::ArrowDown, &t!("media.watch"));
    let on_watch = tv.focus_problem();
    go_to(tv, Key::ArrowRight, &t!("library.add"));
    let on_lists = tv.focus_problem();
    go_to(tv, Key::ArrowLeft, &t!("media.watch"));

    assert_eq!(on_watch, None);
    assert_eq!(on_lists, None);
}

#[test]
fn a_phone_plays_a_card_from_its_page() {
    for (name, Device { size, .. }) in [("cards-upright", PHONE), ("cards-side", PHONE_ON_ITS_SIDE)] {
        let mut cards = Cards::on(Profile::handheld(), size, name, &only_sources(HD), services());
        cards.open(news());

        for label in [t!("media.watch").as_ref(), "Dubbed", "Part one"] {
            wait_for(&mut cards.tv, label);
            cards.tv.harness.query_all_by_label(label).last().unwrap().click();
            cards.tv.settle();
        }

        cards.wait_for_player();
        cards.tv.back();
        assert_eq!(cards.player.links(), ["https://cdn.example.com/one.mp4"], "{name}");
        assert!(is_source(cards.tv.app().screen()), "{name}");
    }
}

#[test]
fn a_double_press_starts_one_playback() {
    let mut cards = Cards::with_sources("cards-double", LIVE);
    cards.change(Change::TurnOff(plugin_id()));
    cards.open(live_news());
    cards.change(Change::TurnOn(plugin_id()));
    wait_for(&mut cards.tv, &t!("media.watch"));
    let watch = stop_at(&cards.tv, &t!("media.watch")).unwrap();
    cards.tv.focus_on(watch);

    for _ in 0..2 {
        cards.tv.key_event(Key::Enter, true, false);
        cards.tv.key_event(Key::Enter, false, false);
        cards.tv.frame();
    }

    cards.wait_for_player();
    assert_eq!(cards.player.links().len(), 1);
}
