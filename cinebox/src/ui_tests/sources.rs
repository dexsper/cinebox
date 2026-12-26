//! Watch on a TV with a plugin that brings sources: the popup, the page of a source and the player.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cinebox_core::{
    CacheKey, CatalogItem, HomeRow, HomeRowId, KIND_HOME, KIND_MEDIA, MediaDetails, Store, TmdbId, UiLanguage,
    VideoScale, language_key, media_cache_id,
};
use cinebox_player::{Error, Features, Media, Player, Snapshot, Track, VideoDecoder, VideoOutput};
use cinebox_plugins::{OldData, PluginId, SourceId};
use egui::{Key, Shape, vec2};
use egui_kittest::kittest::Queryable;
use httpmock::MockServer;
use rust_i18n::t;
use serde_json::json;

use super::dpad::Tv;
use super::dpad::plugins::{PATIENCE, choose, go_to, place_of, stop_at, tap, wait_for};
use super::plugins::Folder;
use super::tv::{DUNE, dune};
use crate::app::nav::{NavAction, Screen};
use crate::platform::Profile;
use crate::services::plugins::{Addition, Change, Plugins, change, look_at};
use crate::services::{Services, db_block_on};
use crate::title::card_key;
use crate::widgets::focus;

const CARD: Screen = Screen::Media { kind: DUNE.kind, id: DUNE.id };
const PLUGIN: &str = r#"
import { definePlugin } from "cinebox";

export default definePlugin({
  id: "com.example.cinema",
  name: "Cinema",
  version: "1.0.0",
  api: 1,
  hosts: [],
  extensions: {
    sources: {
      hd: {
        title: "Example HD",
        match: () => ({ data: { page: 7 } }),
        releases: () => [{ id: "dub", title: "Dubbed" }, { id: "sub", title: "Subtitled" }],
        files: () => [{ id: "one", title: "Part one" }, { id: "two", title: "Part two" }],
        stream: (file) => ({ url: `https://cdn.example.com/${file.id}.mp4` }),
        onProgress: () => {},
      },
      sd: {
        title: "Example SD",
        match: () => false,
        releases: () => [],
        files: () => [],
        stream: () => ({ url: "https://cdn.example.com/none.mp4" }),
      },
    },
  },
});
"#;

// Its only source has every title and uses up the memory on the way to the releases.
const GREEDY_PLUGIN: &str = r#"
import { definePlugin } from "cinebox";

export default definePlugin({
  id: "com.example.greedy",
  name: "Greedy",
  version: "1.0.0",
  api: 1,
  hosts: [],
  extensions: {
    sources: {
      hd: {
        title: "Example HD",
        match: () => ({ data: null }),
        releases: () => new Uint8Array(2 ** 30),
        files: () => [],
        stream: () => ({ url: "https://cdn.example.com/none.mp4" }),
      },
    },
  },
});
"#;

// Can check for a title only after the user has filled in its settings.
const LOCKED_PLUGIN: &str = r#"
import { definePlugin, needsLogin } from "cinebox";

export default definePlugin({
  id: "com.example.locked",
  name: "Locked",
  version: "1.0.0",
  api: 1,
  hosts: [],
  extensions: {
    sources: {
      hd: {
        title: "Example HD",
        match: () => { throw needsLogin("No token"); },
        releases: () => [],
        files: () => [],
        stream: () => ({ url: "https://cdn.example.com/none.mp4" }),
      },
    },
  },
});
"#;

// Fails once, then has the title.
const SHAKY_PLUGIN: &str = r#"
import { definePlugin } from "cinebox";

let tries = 0;

export default definePlugin({
  id: "com.example.shaky",
  name: "Shaky",
  version: "1.0.0",
  api: 1,
  hosts: [],
  extensions: {
    sources: {
      hd: {
        title: "Example HD",
        match: () => {
          tries += 1;
          if (tries === 1) throw new Error("no answer");

          return { data: null };
        },
        releases: () => [{ id: "dub", title: "Dubbed" }],
        files: () => [],
        stream: () => ({ url: "https://cdn.example.com/none.mp4" }),
      },
    },
  },
});
"#;

const LONG_PLUGIN: &str = r#"
import { definePlugin } from "cinebox";

const numbers = (count) => Array.from({ length: count }, (_, index) => index + 1);

export default definePlugin({
  id: "com.example.long",
  name: "Long",
  version: "1.0.0",
  api: 1,
  hosts: [],
  extensions: {
    sources: {
      hd: {
        title: { en: "Example HD", ru: "Пример HD" },
        match: () => ({ data: null }),
        releases: () => numbers(300).map((number) => ({ id: `r${number}`, title: `Release ${number}` })),
        files: () => numbers(300).map((number) => ({ id: `f${number}`, title: `Part ${number}` })),
        stream: (file) => ({ url: `https://cdn.example.com/${file.id}.mp4` }),
      },
    },
  },
});
"#;

// Rows a TV shows at once, with those a screen away from them.
const MOST_BUILT_ROWS: usize = 40;

#[derive(Default)]
pub(super) struct FakePlayer {
    links: Mutex<Vec<String>>,
    places: Mutex<Vec<f64>>,
    speed: Mutex<f64>,
    snapshot: Mutex<Snapshot>,
}

struct Cinema {
    tv: Tv,
    player: Arc<FakePlayer>,
    _folder: Folder,
}

impl FakePlayer {
    pub(super) fn links(&self) -> Vec<String> {
        self.links.lock().unwrap().clone()
    }

    /// The seconds that each of [`Self::links`] was to start at.
    pub(super) fn places(&self) -> Vec<f64> {
        self.places.lock().unwrap().clone()
    }

    pub(super) fn speed(&self) -> f64 {
        *self.speed.lock().unwrap()
    }

    /// The video has come to `time`, in seconds.
    pub(super) fn run_to(&self, time: f64, duration: f64) {
        *self.snapshot.lock().unwrap() = Snapshot { time, duration, ..Snapshot::default() };
    }
}

impl Player for FakePlayer {
    fn output(&self) -> VideoOutput {
        VideoOutput::Underlay
    }

    fn features(&self) -> Features {
        Features::ALL
    }

    fn on_change(&self, _wake: Box<dyn Fn() + Send + Sync>) {}

    fn load(&self, media: &Media<'_>) -> Result<(), Error> {
        self.links.lock().unwrap().push(media.url.to_owned());
        self.places.lock().unwrap().push(media.start_seconds);

        Ok(())
    }

    fn stop(&self) {}

    fn set_paused(&self, _paused: bool) -> Result<(), Error> {
        Ok(())
    }

    fn seek_by(&self, _seconds: f64) -> Result<(), Error> {
        Ok(())
    }

    fn seek_to(&self, _seconds: f64) -> Result<(), Error> {
        Ok(())
    }

    fn set_scale(&self, _scale: VideoScale) -> Result<(), Error> {
        Ok(())
    }

    fn set_speed(&self, speed: f64) -> Result<(), Error> {
        *self.speed.lock().unwrap() = speed;

        Ok(())
    }

    fn set_volume(&self, _volume: f64) -> Result<(), Error> {
        Ok(())
    }

    fn set_muted(&self, _muted: bool) -> Result<(), Error> {
        Ok(())
    }

    fn select_audio(&self, _id: i64) -> Result<(), Error> {
        Ok(())
    }

    fn select_subtitle(&self, _id: Option<i64>) -> Result<(), Error> {
        Ok(())
    }

    fn set_subtitle_scale(&self, _scale: f64) -> Result<(), Error> {
        Ok(())
    }

    fn set_subtitle_delay(&self, _seconds: f64) -> Result<(), Error> {
        Ok(())
    }

    fn tracks(&self) -> Vec<Track> {
        Vec::new()
    }

    fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap().clone()
    }

    fn video_decoder(&self) -> Option<VideoDecoder> {
        None
    }
}

impl Cinema {
    fn open(name: &str) -> Self {
        Self::with_plugin(name, PLUGIN)
    }

    fn with_plugin(name: &str, code: &str) -> Self {
        let (mut tv, player, folder) = start(name, code, services(), Tv::new);
        choose(&mut tv, "Dune");

        Self { tv, player, _folder: folder }
    }
}

/// The app on Home of `device`, with a plugin in the folder. The folder is removed when it is dropped.
pub(super) fn start(
    name: &str,
    code: &str,
    mut services: Services,
    device: impl FnOnce(Services) -> Tv,
) -> (Tv, Arc<FakePlayer>, Folder) {
    let folder = Folder::new(name);
    let player = Arc::new(FakePlayer::default());
    let shared_player = Arc::clone(&player);
    services.plugins = Plugins::new(Some(folder.0.clone()));
    services.player = Some(shared_player);

    let mut tv = device(services);
    install_plugin(&mut tv, code);

    (tv, player, folder)
}

pub(super) fn services() -> Services {
    let db = db_block_on(Store::memory()).unwrap();
    let language = language_key(Some(UiLanguage::English.tmdb_code()));
    let title = String::from("Dune");
    let film = CatalogItem { id: DUNE.id, kind: DUNE.kind, title, year: None, vote: None, poster_path: None };

    for id in HomeRowId::REMOTE {
        let row = HomeRow { id, items: vec![film.clone()], error: None };
        let key = CacheKey { language, kind: KIND_HOME, id: id.as_key() };
        db_block_on(db.put_json(key, &row, &[])).unwrap();
    }

    let id = media_cache_id(DUNE.kind, DUNE.id);
    let key = CacheKey { language, kind: KIND_MEDIA, id: &id };
    let card = MediaDetails { imdb_id: Some(String::from("tt1160419")), ..dune() };
    db_block_on(db.put_json(key, &card, &[])).unwrap();

    let mut services = Services::offline(Arc::new(db));
    services.settings.general.hidden_home_rows = HomeRowId::REMOTE[1..].to_vec();

    services
}

pub(super) fn wait_until(tv: &mut Tv, what: &str, is_done: impl Fn(&mut Tv) -> bool) {
    let started_at = Instant::now();

    while !is_done(tv) {
        assert!(started_at.elapsed() < PATIENCE, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(10));
        tv.frame();
    }
}

pub(super) fn install_plugin(tv: &mut Tv, code: &str) {
    let services = tv.app().services_mut();
    services.plugins.open(&services.settings);
    wait_until(tv, "the plugins", |tv| tv.app().services_mut().plugins.registry().is_some());

    let plugins = &tv.app().services_mut().plugins;
    let registry = Arc::clone(plugins.registry().unwrap());
    let file = Addition::File { name: String::from("index.ts"), contents: code.into() };
    let candidate = db_block_on(look_at(Arc::clone(&registry), file)).unwrap();
    let install = Change::Install { candidate, old_data: OldData::Keep };
    db_block_on(change(registry, install)).unwrap();
}

fn act(tv: &mut Tv, action: NavAction) {
    let ctx = tv.harness.ctx.clone();
    tv.app().act(action, &ctx);
    tv.settle();
}

fn open_popup(tv: &mut Tv) {
    choose(tv, &t!("media.watch"));
    wait_for(tv, &t!("sources.title"));
}

// Text that is only painted: a screen reader, and so the harness, does not see it.
pub(super) fn is_painted(tv: &Tv, text: &str) -> bool {
    let mut shapes = tv.harness.output().shapes.iter().map(|clipped| &clipped.shape);

    shapes.any(|shape| matches!(shape, Shape::Text(painted) if painted.galley.text() == text))
}

fn pick_source(tv: &mut Tv) {
    open_popup(tv);
    wait_until(tv, "the source to be found", |tv| is_painted(tv, &t!("sources.found")));
    choose(tv, "Example HD");
}

fn open_source(tv: &mut Tv) {
    pick_source(tv);
    wait_for(tv, "Dubbed");
}

#[test]
fn without_plugins_watch_opens_the_torrents() {
    let mut tv = Tv::new(services());
    choose(&mut tv, "Dune");

    choose(&mut tv, &t!("media.watch"));

    assert_eq!(tv.app().screen(), Screen::Torrents { kind: DUNE.kind, id: DUNE.id });
}

/// Keeps the page of another title in the database of `services`.
fn heat(services: &Services) -> CatalogItem {
    let details = MediaDetails { id: TmdbId::new(2), title: String::from("Heat"), ..dune() };
    let language = language_key(Some(UiLanguage::English.tmdb_code()));
    let id = media_cache_id(details.kind, details.id);
    let key = CacheKey { language, kind: KIND_MEDIA, id: &id };
    db_block_on(services.db.as_ref().unwrap().put_json(key, &details, &[])).unwrap();

    CatalogItem {
        id: details.id,
        kind: details.kind,
        title: details.title,
        year: details.year,
        vote: details.vote,
        poster_path: details.poster_path,
    }
}

#[test]
fn torrents_that_others_have_replaced_are_not_on_the_way_back() {
    let services = services();
    let item = heat(&services);
    let (kind, id) = (item.kind, item.id);
    let mut tv = Tv::new(services);

    choose(&mut tv, "Dune");
    choose(&mut tv, &t!("media.watch"));
    act(&mut tv, NavAction::OpenSearch { query: String::from("Heat") });
    act(&mut tv, NavAction::OpenMedia { item });
    choose(&mut tv, &t!("media.watch"));
    assert_eq!(tv.app().screen(), Screen::Torrents { kind, id });

    tv.back();
    assert_eq!(tv.app().screen(), Screen::Media { kind, id });
    tv.back();
    assert_eq!(tv.app().screen(), Screen::Search);
    tv.back();

    assert_eq!(tv.app().screen(), CARD);
    choose(&mut tv, &t!("media.watch"));
    wait_for(&mut tv, &t!("torrents.need_parser"));
}

#[test]
fn back_to_a_title_that_loads_again_lands_where_the_remote_was() {
    let services = services();
    let item = heat(&services);
    let mut tv = Tv::new(services);

    choose(&mut tv, "Dune");
    wait_for(&mut tv, &t!("media.watch"));
    go_to(&mut tv, Key::ArrowDown, &t!("media.watch"));

    act(&mut tv, NavAction::OpenSearch { query: String::from("Heat") });
    act(&mut tv, NavAction::OpenMedia { item });
    wait_for(&mut tv, &t!("media.watch"));

    tv.back();
    tv.back();
    wait_for(&mut tv, &t!("media.watch"));

    assert_eq!(tv.app().screen(), CARD);
    assert_eq!(tv.focused(), stop_at(&tv, &t!("media.watch")));
}

#[test]
fn files_left_open_do_not_take_back_from_another_page() {
    let tracker = MockServer::start();
    let magnet = format!("magnet:?xt=urn:btih:{}", "d".repeat(40));
    let release = json!({ "Title": "Dune Part One 1080p", "MagnetUri": magnet, "Size": 1, "Seeders": 3 });

    tracker.mock(|_, then| {
        then.status(200).json_body(json!({ "Results": [release] }));
    });

    let mut services = services();
    services.settings.parser.url = tracker.base_url();
    services.settings.torrserver.url.clear();
    let mut phone = Tv::on(services, Profile::handheld(), vec2(390.0, 844.0));

    tap(&mut phone, "Dune");
    wait_for(&mut phone, &t!("media.watch"));

    tap(&mut phone, &t!("media.watch"));
    tap(&mut phone, "Dune Part One");

    let torrents = phone.app().screen();
    // No server to read the files from, and the page of the files says so.
    wait_for(&mut phone, &t!("torrents.need_torrserver"));

    act(&mut phone, NavAction::OpenSearch { query: String::from("Heat") });
    act(&mut phone, NavAction::GoBack);

    assert_eq!(phone.app().screen(), torrents);
    assert!(place_of(&phone, &t!("torrents.need_torrserver")).is_some(), "the files are as they were left");

    act(&mut phone, NavAction::GoBack);
    assert_eq!(phone.app().screen(), torrents, "Back closes the files first");

    act(&mut phone, NavAction::GoBack);
    assert_eq!(phone.app().screen(), CARD);
}

#[test]
fn back_closes_the_popup_and_stays_on_the_card() {
    let mut cinema = Cinema::open("sources-back");
    let tv = &mut cinema.tv;
    open_popup(tv);

    tv.back();

    assert_eq!(place_of(tv, &t!("sources.title")), None);
    assert_eq!(tv.app().screen(), CARD);
}

#[test]
fn a_source_with_the_title_lists_its_releases() {
    let mut cinema = Cinema::open("sources-releases");
    let tv = &mut cinema.tv;

    open_source(tv);

    assert_eq!(tv.app().screen(), Screen::Source { kind: DUNE.kind, id: DUNE.id });
    assert!(place_of(tv, "Subtitled").is_some(), "every release is listed");
}

#[test]
fn the_page_of_a_plugin_that_was_stopped_stays_with_the_error() {
    let mut cinema = Cinema::with_plugin("sources-stopped", GREEDY_PLUGIN);
    let tv = &mut cinema.tv;

    pick_source(tv);
    wait_for(tv, &t!("error.plugin_out_of_memory"));

    assert_eq!(tv.app().screen(), Screen::Source { kind: DUNE.kind, id: DUNE.id });
}

#[test]
fn a_source_without_the_title_cannot_be_picked() {
    let mut cinema = Cinema::open("sources-missing");
    let tv = &mut cinema.tv;
    open_popup(tv);
    wait_until(tv, "the source to have nothing", |tv| is_painted(tv, &t!("sources.not_found")));

    tv.harness.query_all_by_label("Example SD").last().unwrap().click();
    tv.settle();

    assert_eq!(tv.app().screen(), CARD);
    assert!(place_of(tv, &t!("sources.title")).is_some(), "the popup waits for another choice");
}

#[test]
fn back_from_a_source_lands_on_watch() {
    let mut cinema = Cinema::open("sources-focus");
    let tv = &mut cinema.tv;
    open_source(tv);

    tv.back();
    wait_for(tv, &t!("media.watch"));

    assert_eq!(tv.app().screen(), CARD);
    assert_eq!(tv.focused(), stop_at(tv, &t!("media.watch")));
}

#[test]
fn the_picked_file_plays_from_the_link_of_the_plugin() {
    let mut cinema = Cinema::open("sources-play");
    let player = Arc::clone(&cinema.player);
    let tv = &mut cinema.tv;
    open_source(tv);

    choose(tv, "Dubbed");
    choose(tv, "Part two");
    wait_until(tv, "the player", |_| !player.links().is_empty());

    assert_eq!(player.links(), ["https://cdn.example.com/two.mp4"]);
}

#[test]
fn the_player_tells_that_the_stream_loads() {
    let mut cinema = Cinema::open("sources-loading");
    let player = Arc::clone(&cinema.player);
    let tv = &mut cinema.tv;
    open_source(tv);

    choose(tv, "Dubbed");
    choose(tv, "Part two");
    wait_until(tv, "the player", |_| !player.links().is_empty());
    tv.settle();

    assert!(is_painted(tv, &t!("player.preloading")));
}

#[test]
fn a_source_that_needs_a_login_opens_the_plugin_settings() {
    let mut cinema = Cinema::with_plugin("sources-login", LOCKED_PLUGIN);
    let tv = &mut cinema.tv;
    open_popup(tv);
    wait_until(tv, "the source to fail", |tv| is_painted(tv, &t!("sources.plugin_settings")));

    choose(tv, "Example HD");

    wait_for(tv, &t!("plugins.add_link"));
    assert_eq!(place_of(tv, &t!("sources.title")), None);
}

#[test]
fn a_source_that_failed_is_asked_again() {
    let mut cinema = Cinema::with_plugin("sources-shaky", SHAKY_PLUGIN);
    let tv = &mut cinema.tv;
    open_popup(tv);
    wait_until(tv, "the source to fail", |tv| is_painted(tv, &t!("common.retry")));

    choose(tv, "Example HD");

    wait_until(tv, "the source to be found", |tv| is_painted(tv, &t!("sources.found")));
}

#[test]
fn torrents_are_remembered_after_a_source() {
    let mut cinema = Cinema::open("sources-torrents");
    let tv = &mut cinema.tv;
    tv.app().services_mut().settings.parser.url = String::from("http://127.0.0.1:1");
    open_source(tv);
    tv.back();

    open_popup(tv);
    choose(tv, &t!("sources.torrents"));
    wait_until(tv, "the torrents", |tv| matches!(tv.app().screen(), Screen::Torrents { .. }));
    tv.back();
    open_popup(tv);
    wait_until(tv, "the source to be found", |tv| is_painted(tv, &t!("sources.found")));
    tv.settle();

    assert_eq!(tv.focused(), stop_at(tv, &t!("sources.torrents")));
}

#[test]
fn a_source_is_remembered_as_soon_as_it_is_opened() {
    let mut cinema = Cinema::open("sources-remembered");
    let tv = &mut cinema.tv;
    open_source(tv);
    tv.back();

    open_popup(tv);
    wait_until(tv, "the source to be found", |tv| is_painted(tv, &t!("sources.found")));
    tv.settle();

    assert_eq!(tv.focused(), stop_at(tv, "Example HD"));
}

#[test]
fn a_source_chosen_in_an_earlier_run_gets_the_focus() {
    let mut cinema = Cinema::open("sources-earlier");
    let tv = &mut cinema.tv;
    let source = SourceId { plugin: PluginId::parse("com.example.cinema").unwrap(), source: String::from("hd") };
    let registry = Arc::clone(tv.app().services_mut().plugins.registry().unwrap());
    db_block_on(registry.set_last_source(&card_key(DUNE), &source)).unwrap();

    open_popup(tv);
    wait_until(tv, "the source to be found", |tv| is_painted(tv, &t!("sources.found")));
    tv.settle();

    assert_eq!(tv.focused(), stop_at(tv, "Example HD"));
}

#[test]
fn a_long_list_builds_only_the_rows_near_the_view() {
    let mut cinema = Cinema::with_plugin("sources-long", LONG_PLUGIN);
    let tv = &mut cinema.tv;
    pick_source(tv);
    wait_for(tv, "Release 1");
    let release_rows = focus::placed(&tv.harness.ctx).len();

    choose(tv, "Release 2");
    wait_for(tv, "Part 1");
    let file_rows = focus::placed(&tv.harness.ctx).len();

    assert!(release_rows < MOST_BUILT_ROWS, "{release_rows} releases are built");
    assert!(file_rows < MOST_BUILT_ROWS, "{file_rows} files are built");
}

#[test]
fn the_remote_goes_down_a_long_list() {
    let mut cinema = Cinema::with_plugin("sources-down", LONG_PLUGIN);
    let tv = &mut cinema.tv;
    pick_source(tv);
    choose(tv, "Release 1");
    wait_for(tv, "Part 1");

    go_to(tv, Key::ArrowDown, "Part 30");

    assert_eq!(tv.focused(), stop_at(tv, "Part 30"));
}

#[test]
fn another_language_loads_the_page_again() {
    let mut cinema = Cinema::with_plugin("sources-language", LONG_PLUGIN);
    let tv = &mut cinema.tv;
    pick_source(tv);
    choose(tv, "Release 1");
    wait_for(tv, "Part 1");

    tv.app().services_mut().settings.general.language = UiLanguage::Russian;
    wait_for(tv, "Пример HD");
    wait_for(tv, "Release 1");
    crate::i18n::apply(UiLanguage::English);

    assert_eq!(place_of(tv, "Part 1"), None);
}

fn turn_off(tv: &mut Tv) {
    let registry = Arc::clone(tv.app().services_mut().plugins.registry().unwrap());
    let plugin = PluginId::parse("com.example.cinema").unwrap();
    db_block_on(change(registry, Change::TurnOff(plugin))).unwrap();
    tv.settle();
}

#[test]
fn turning_the_plugin_off_leaves_the_releases_for_the_title() {
    let mut cinema = Cinema::open("sources-lost");
    let tv = &mut cinema.tv;
    open_source(tv);

    turn_off(tv);
    wait_for(tv, &t!("media.watch"));

    assert_eq!(tv.app().screen(), CARD);
    assert_eq!(tv.focused(), stop_at(tv, &t!("media.watch")));
}

#[test]
fn turning_the_plugin_off_closes_the_popup_over_the_title() {
    let mut cinema = Cinema::open("sources-popup-lost");
    let tv = &mut cinema.tv;
    open_popup(tv);

    turn_off(tv);

    assert_eq!(place_of(tv, &t!("sources.title")), None);
    assert_eq!(tv.app().screen(), CARD);
}

#[test]
fn back_from_every_viewing_lands_on_the_release() {
    let one_file = PLUGIN.replace(r#", { id: "two", title: "Part two" }"#, "");
    let mut cinema = Cinema::with_plugin("sources-viewings", &one_file);
    let player = Arc::clone(&cinema.player);
    let tv = &mut cinema.tv;
    open_source(tv);

    for viewing in 1..=3 {
        choose(tv, "Subtitled");
        wait_until(tv, "the player", |_| player.links().len() == viewing);
        tv.settle();

        tv.back();
        wait_for(tv, "Part one");
        tv.back();
        wait_until(tv, "the files to close", |tv| place_of(tv, "Part one").is_none());
        tv.settle();

        assert_eq!(tv.focused(), stop_at(tv, "Subtitled"), "after viewing {viewing}");
    }
}
