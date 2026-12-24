//! The section of a plugin in the whole app, on a TV and on a phone.
//!
//! Every test has a plugin of its own. What the plugin was asked for is read off the titles of its cards.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cinebox_core::{CatalogItem, MediaKind, SecretString, Store, TmdbId, UiLanguage};
use cinebox_plugins::{Call, PluginId, Target};
use egui::{Id, Key, Rect};
use egui_kittest::kittest::Queryable;
use rust_i18n::t;

use super::dpad::Tv;
use super::dpad::plugins::{choose, place_of, tap, wait_for};
use super::plugins::Folder;
use super::sources;
use super::support::{Device, PHONE, PHONE_ON_ITS_SIDE, offline_services, put_tmdb_card};
use crate::app::nav::Screen;
use crate::services::{Services, db_block_on};
use crate::widgets::focus;

mod away;
mod entering;
mod old;

/// Far more than are near the view of a TV, far fewer than any long section has.
const MOST_BUILT_TILES: usize = 120;

/// Long enough for a wrong answer to arrive.
const A_WHILE: Duration = Duration::from_millis(600);

const LOCKED: &str = "films: {
  title: 'Films',
  load: () => {
    if (!token) throw needsLogin('No token');
    return { items: films(3) };
  },
},";

/// The app with a plugin whose folder is removed with it.
struct Cinema {
    tv: Tv,
    _folder: Folder,
}

impl Cinema {
    /// On a TV, on Home.
    fn new(name: &str, sections: &str) -> Self {
        Self::with_services(name, sections, offline_services())
    }

    /// On a TV, in the section called Films.
    fn open(name: &str, sections: &str) -> Self {
        let mut cinema = Self::new(name, sections);
        choose(&mut cinema.tv, "Films");

        cinema
    }

    fn with_services(name: &str, sections: &str, services: Services) -> Self {
        Self::start(name, sections, services, Tv::new)
    }

    /// On a phone, on Home.
    fn on_phone(name: &str, sections: &str, Device { profile, size, .. }: Device) -> Self {
        Self::start(name, sections, offline_services(), |services| Tv::on(services, profile, size))
    }

    fn start(name: &str, sections: &str, services: Services, device: impl FnOnce(Services) -> Tv) -> Self {
        let (tv, _, folder) = sources::start(name, &plugin(sections), services, device);

        Self { tv, _folder: folder }
    }
}

/// `sections` may use `films(count, page)`, `token` and `loads`, which counts for the whole plugin.
fn plugin(sections: &str) -> String {
    format!(
        "import {{ definePlugin, language, needsLogin, tmdb }} from 'cinebox';

        let token = '';
        let loads = 0;

        const films = (count, page = 1, tail = '') => Array.from({{ length: count }}, (_, index) => {{
          const number = (page - 1) * count + index + 1;

          return {{ id: `${{number}}`, title: `Film ${{number}}${{tail}}` }};
        }});
        const card = (title) => ({{ id: '1', title }});
        const options = (...titles) => titles.map((title) => ({{ id: title.toLowerCase(), title }}));
        const pause = (ms) => new Promise((done) => setTimeout(done, ms));

        export default definePlugin({{
          id: 'com.example.cinema', name: 'Cinema', version: '1.0.0', api: 1, hosts: [],
          settings: {{ login: {{ type: 'action', title: 'Log in', run: () => {{ token = 'x'; }} }} }},
          extensions: {{ sections: {{ {sections} }} }},
        }});"
    )
}

/// Frames for [`A_WHILE`].
fn let_time_pass(tv: &mut Tv) {
    let started_at = Instant::now();

    while started_at.elapsed() < A_WHILE {
        std::thread::sleep(Duration::from_millis(5));
        tv.frame();
    }
}

fn is_shown(tv: &Tv, label: &str) -> bool {
    place_of(tv, label).is_some()
}

/// The filter in which `option` is chosen.
fn filter_with(tv: &Tv, option: &str) -> Option<Id> {
    let place = tv.harness.query_by_value(option)?.rect().center();
    let stops = focus::placed(&tv.harness.ctx);

    stops.into_iter().rfind(|stop| stop.rect.contains(place)).map(|stop| stop.id)
}

fn press_to_filter(tv: &mut Tv, arrow: Key, option: &str) {
    tv.press_until(arrow, option, |tv| tv.focused().is_some() && tv.focused() == filter_with(tv, option));
}

/// Chooses another option of a filter with the D-pad, which has to be below the filters.
fn change_filter(tv: &mut Tv, from: &str, to: &str) {
    press_to_filter(tv, Key::ArrowUp, from);
    tv.press(Key::Enter);
    tv.press_to(Key::ArrowDown, to);
    tv.press(Key::Enter);
    // As every list of options in the app, it is open until Back.
    tv.back();
}

/// Opens another entry of the menu, with the D-pad on the menu or somewhere on the page.
fn open_entry(tv: &mut Tv, arrow: Key, name: &str) {
    tv.press_until(Key::ArrowLeft, "the menu", is_in_menu);
    tv.press_to(arrow, name);
    tv.press(Key::Enter);
}

fn is_in_menu(tv: &Tv) -> bool {
    let menu = tv.harness.query_by_label(&t!("rail.home")).map(|home| home.rect());
    let stops = focus::placed(&tv.harness.ctx);
    let stop = stops.iter().find(|stop| Some(stop.id) == tv.focused());

    menu.zip(stop).is_some_and(|(menu, stop)| menu.x_range().contains(stop.rect.center().x))
}

fn go_home(tv: &mut Tv) {
    open_entry(tv, Key::ArrowUp, &t!("rail.home"));
    assert_eq!(tv.app().screen(), Screen::Home);
}

/// Goes home and opens the section again, both with the menu.
fn leave_and_return(tv: &mut Tv) {
    go_home(tv);
    open_entry(tv, Key::ArrowDown, "Films");
}

fn log_in(tv: &mut Tv) {
    let registry = Arc::clone(tv.app().services_mut().plugins.registry().unwrap());
    let plugin = PluginId::parse("com.example.cinema").unwrap();
    let login = Call::new(Target::Action { setting: String::from("login") });

    db_block_on(registry.call(&plugin, &login)).unwrap();
}

fn tile_rect(tv: &Tv, name: &str) -> Option<Rect> {
    let tile = focus::placed(&tv.harness.ctx).into_iter().find(|stop| tv.name_of(stop.id) == name);

    tile.map(|tile| tile.rect)
}

#[test]
fn a_grid_goes_on_to_the_last_page() {
    let section = "films: { title: 'Films', load: ({ page }) => ({ items: films(60, page), hasMore: page < 3 }) },";
    let mut cinema = Cinema::open("section-grid", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    assert!(!is_shown(tv, "Film 61"), "a page is only loaded near the end of the last one");

    tv.press_to(Key::ArrowRight, "Film 1");
    tv.press_to(Key::ArrowDown, "Film 121");
    // Pressed too often on purpose.
    for _ in 0..15 {
        tv.press(Key::ArrowDown);
    }

    assert!(is_shown(tv, "Film 180"));
    assert!(!is_shown(tv, "Film 181"));
    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn a_long_section_builds_only_the_tiles_near_the_view() {
    let grid = "films: { title: 'Films', load: () => ({ items: films(1000) }) },";
    let shelves = "films: { title: 'Films', load: () => ({
      shelves: Array.from({ length: 50 }, (_, shelf) => ({ id: `${shelf}`, title: `Shelf ${shelf}`, items: films(20) })),
    }) },";

    for (name, section) in [("section-long-grid", grid), ("section-long-shelves", shelves)] {
        let mut cinema = Cinema::open(name, section);
        let tv = &mut cinema.tv;
        wait_for(tv, "Film 1");

        let built = focus::placed(&tv.harness.ctx).len();

        assert!(built < MOST_BUILT_TILES, "{name} builds {built}");
    }
}

#[test]
fn the_remote_goes_through_filters_and_shelves_and_back_to_the_menu() {
    let section = "films: {
      title: 'Films',
      filters: [{ id: 'genre', title: 'Genre', options: options('All', 'News') }],
      load: () => ({ shelves: [
        { id: 'empty', title: 'Nothing', items: [] },
        { id: 'new', title: 'New', items: films(40) },
        { id: 'old', title: 'Old', items: films(50, 2) },
      ] }),
    },";
    let mut cinema = Cinema::open("section-shelves", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Old");
    assert!(!is_shown(tv, "Nothing"));

    tv.press_to(Key::ArrowRight, "Film 1");
    press_to_filter(tv, Key::ArrowUp, "All");
    tv.press_to(Key::ArrowDown, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 40");
    tv.press_to(Key::ArrowLeft, "Film 1");
    tv.press_to(Key::ArrowDown, "Film 51");
    tv.press_until(Key::ArrowLeft, "the menu", is_in_menu);

    assert_eq!(tv.focused_name(), "Films");
    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn a_shelf_is_scrolled_only_in_its_own_section_and_for_its_own_filter() {
    let section = "
      films: {
        title: 'Films',
        filters: [{ id: 'genre', title: 'Genre', options: options('All', 'News') }],
        load: ({ filter }) => ({ shelves: [{ id: 'new', title: 'New', items: films(14, 1, ` of ${filter.genre}`) }] }),
      },
      shows: {
        title: 'Shows',
        load: () => ({ shelves: [{ id: 'new', title: 'New', items: films(14, 1, ' of shows') }] }),
      },";
    let mut cinema = Cinema::new("section-shelf-scroll", section);
    let tv = &mut cinema.tv;
    choose(tv, "Cinema");
    open_entry(tv, Key::ArrowDown, "Films");
    wait_for(tv, "Film 1 of all");
    tv.press_until(Key::ArrowRight, "the page", |tv| !is_in_menu(tv));
    tv.press_to(Key::ArrowRight, "Film 14 of all");
    assert!(!is_shown(tv, "Film 1 of all"));

    change_filter(tv, "All", "News");
    wait_for(tv, "Film 1 of news");
    tv.press_to(Key::ArrowDown, "Film 1 of news");
    tv.press_to(Key::ArrowRight, "Film 14 of news");
    open_entry(tv, Key::ArrowDown, "Shows");

    wait_for(tv, "Film 1 of shows");
}

#[test]
fn a_filter_starts_with_its_first_option_and_another_one_loads_the_first_page() {
    let section = "films: {
      title: 'Films',
      filters: [
        { id: 'genre', title: 'Genre', options: options('All', 'News') },
        { id: 'sort', title: 'Sort', options: options('New', 'Old') },
      ],
      load: ({ page, filter }) => ({ items: [card(`Page ${page} ${filter.genre} ${filter.sort}`)] }),
    },";
    let mut cinema = Cinema::open("section-fixed", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Page 1 all new");
    tv.press_to(Key::ArrowRight, "Page 1 all new");

    change_filter(tv, "All", "News");
    wait_for(tv, "Page 1 news new");

    assert!(!is_shown(tv, "Page 1 all new"));
    assert_eq!(tv.focused(), filter_with(tv, "News"));
    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn an_option_far_down_its_list_leaves_the_page_where_it_is() {
    let section = "films: {
      title: 'Films',
      filters: [{ id: 'country', title: 'Country', options: Array.from({ length: 90 }, (_, n) => ({ id: `${n}`, title: `Land ${n}` })) }],
      load: ({ filter }) => ({ items: films(60, 1, ` of ${filter.country}`) }),
    },";
    let mut cinema = Cinema::open("section-options", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1 of 0");
    tv.press_to(Key::ArrowRight, "Film 1 of 0");
    change_filter(tv, "Land 0", "Land 30");
    wait_for(tv, "Film 1 of 30");
    let place = tile_rect(tv, "Film 1 of 30");

    tv.press(Key::Enter);
    let_time_pass(tv);

    assert_eq!(tv.focused_name(), "Land 30");
    assert_eq!(tv.focus_problem(), None);
    assert!(place.is_some());
    assert_eq!(tile_rect(tv, "Film 1 of 30"), place);
}

#[test]
fn computed_filters_come_before_the_cards() {
    let section = "films: {
      title: 'Films',
      filters: async () => {
        await pause(50);
        return [{ id: 'genre', title: 'Genre', options: options('All', 'News') }, { id: 'none', title: 'None', options: [] }];
      },
      load: ({ filter }) => ({ items: [card(`Heard ${JSON.stringify(filter)}`)] }),
    },";
    let mut cinema = Cinema::open("section-computed", section);
    let tv = &mut cinema.tv;

    wait_for(tv, r#"Heard {"genre":"all"}"#);
    tv.press_to(Key::ArrowRight, r#"Heard {"genre":"all"}"#);
    change_filter(tv, "All", "News");

    wait_for(tv, r#"Heard {"genre":"news"}"#);
}

#[test]
fn a_late_answer_for_the_filter_before_is_ignored() {
    let section = "films: {
      title: 'Films',
      filters: [{ id: 'speed', title: 'Speed', options: options('Fast', 'Slow') }],
      load: async ({ filter }) => {
        const number = ++loads;
        if (filter.speed === 'slow') await pause(400);
        return { items: [card(`${filter.speed} answer ${number}`)] };
      },
    },";
    let mut cinema = Cinema::open("section-late", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "fast answer 1");
    tv.press_to(Key::ArrowRight, "fast answer 1");

    change_filter(tv, "Fast", "Slow");
    assert!(!is_shown(tv, "fast answer 1"));
    assert_eq!(tv.focused(), filter_with(tv, "Slow"), "the D-pad stays while nothing is below");
    tv.press(Key::Enter);
    tv.press_to(Key::ArrowUp, "Fast");
    tv.press(Key::Enter);
    wait_for(tv, "fast answer 3");
    let_time_pass(tv);

    assert!(is_shown(tv, "fast answer 3"));
    assert!(!is_shown(tv, "slow answer 2"));
}

#[test]
fn a_failed_section_is_loaded_again_on_request() {
    let section = "films: {
      title: 'Films',
      load: () => {
        loads += 1;
        if (loads === 1) throw new Error('no such server');
        return { items: films(3) };
      },
    },";
    let mut cinema = Cinema::open("section-retry", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "no such server");

    choose(tv, &t!("common.retry"));

    wait_for(tv, "Film 1");
    assert!(!is_shown(tv, "no such server"));
}

#[test]
fn a_failed_page_leaves_the_grid_and_can_be_loaded_again() {
    let section = "films: {
      title: 'Films',
      load: ({ page }) => {
        loads += 1;
        if (loads === 2) throw new Error('no such server');
        return { items: films(4, page), hasMore: page < 2 };
      },
    },";
    let mut cinema = Cinema::open("section-page-retry", section);
    let tv = &mut cinema.tv;
    wait_for(tv, &t!("common.retry"));
    assert!(is_shown(tv, "Film 4"));

    tv.press_to(Key::ArrowRight, "Film 1");
    tv.press_to(Key::ArrowDown, &t!("common.retry"));
    tv.press(Key::Enter);

    wait_for(tv, "Film 8");
    assert!(!is_shown(tv, &t!("common.retry")));
}

#[test]
fn a_section_that_needs_a_login_leads_to_the_plugins() {
    let mut cinema = Cinema::open("section-login", LOCKED);
    let tv = &mut cinema.tv;
    wait_for(tv, "No token");

    choose(tv, &t!("sources.plugin_settings"));

    wait_for(tv, &t!("plugins.add_link"));
}

#[test]
fn a_login_loads_the_section_again() {
    let mut cinema = Cinema::open("section-logged-in", LOCKED);
    let tv = &mut cinema.tv;
    wait_for(tv, "No token");

    log_in(tv);

    wait_for(tv, "Film 1");
}

#[test]
fn a_login_elsewhere_makes_a_kept_section_old() {
    let section = "films: {
      title: 'Films',
      load: () => ({ items: films(3, 1, token ? ' for you' : ' for all'), maxAge: 3600 }),
    },";
    let mut cinema = Cinema::open("section-stale", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1 for all");
    go_home(tv);
    log_in(tv);

    open_entry(tv, Key::ArrowDown, "Films");

    wait_for(tv, "Film 1 for you");
}

#[test]
fn a_title_of_tmdb_gets_its_name_from_there() {
    let db = Arc::new(db_block_on(Store::memory()).unwrap());
    let title = String::from("The Matrix");
    let id = TmdbId::new(603);
    let item = CatalogItem { id, kind: MediaKind::Movie, title, year: Some(1999), vote: None, poster_path: None };
    put_tmdb_card(&db, UiLanguage::English, &item).unwrap();
    let section = "films: { title: 'Films', load: () => ({ items: [
      tmdb.movie(603, { title: 'Matrix of the plugin' }),
      tmdb.movie(604),
      tmdb.movie(605, { title: 'Unknown to TMDB' }),
    ] }) },";
    let mut cinema = Cinema::with_services("section-tmdb", section, Services::offline(db));
    let tv = &mut cinema.tv;

    choose(tv, "Films");

    wait_for(tv, "The Matrix");
    // TMDB cannot be reached for the others.
    wait_for(tv, "TMDB 604");
    assert!(is_shown(tv, "Unknown to TMDB"));
}

#[test]
fn without_a_tmdb_key_the_section_shows_what_the_plugin_gave() {
    let mut services = offline_services();
    services.settings.tmdb.api_key = SecretString::from("");
    let section = "films: { title: 'Films', load: () => ({ items: [
      tmdb.movie(603, { title: 'Matrix of the plugin' }), tmdb.movie(604), ...films(1),
    ] }) },";
    let mut cinema = Cinema::with_services("section-keyless", section, services);
    let tv = &mut cinema.tv;

    choose(tv, "Films");
    wait_for(tv, "Film 1");

    assert!(is_shown(tv, "Matrix of the plugin"));
    assert!(is_shown(tv, "TMDB 604"));
}

#[test]
fn back_from_a_title_lands_on_its_tile_and_loads_nothing() {
    let section = "films: { title: 'Films', load: ({ page }) => {
      loads += 1;
      const items = films(60, page, `, load ${loads}`);
      items[36] = tmdb.movie(603, { title: 'The Matrix' });
      return { items, hasMore: page < 2, maxAge: 3600 };
    } },";
    let mut cinema = Cinema::open("section-back", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1, load 1");
    tv.press_to(Key::ArrowRight, "Film 1, load 1");
    tv.press_to(Key::ArrowDown, "The Matrix");
    let_time_pass(tv);
    let before = (tv.focused(), tile_rect(tv, "The Matrix"));

    tv.press(Key::Enter);
    assert!(matches!(tv.app().screen(), Screen::Media { .. }));
    let_time_pass(tv);
    tv.back();
    let_time_pass(tv);

    assert_eq!((tv.focused(), tile_rect(tv, "The Matrix")), before);
    assert!(is_shown(tv, "Film 38, load 1"));
    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn a_section_opened_again_within_its_age_is_as_it_was() {
    let section = "
      films: { title: 'Films', load: () => ({ items: films(60, 1, `, load ${++loads}`), maxAge: 3600 }) },
      shows: { title: 'Shows', load: () => ({ items: [card(`Show, load ${++loads}`)] }) },";
    let mut cinema = Cinema::new("section-kept", section);
    let tv = &mut cinema.tv;
    choose(tv, "Cinema");
    open_entry(tv, Key::ArrowDown, "Films");
    wait_for(tv, "Film 1, load 1");
    tv.press_until(Key::ArrowRight, "the page", |tv| !is_in_menu(tv));
    tv.press_to(Key::ArrowDown, "Film 37, load 1");
    let_time_pass(tv);
    let place = tile_rect(tv, "Film 37, load 1");

    open_entry(tv, Key::ArrowDown, "Shows");
    wait_for(tv, "Show, load 2");
    open_entry(tv, Key::ArrowUp, "Films");
    let_time_pass(tv);

    assert!(place.is_some());
    assert_eq!(tile_rect(tv, "Film 37, load 1"), place);
}

#[test]
fn an_old_section_shows_what_it_had_until_all_its_pages_are_new() {
    let section = "films: { title: 'Films', load: async ({ page }) => {
      loads += 1;
      if (loads > 2) await pause(100);
      return { items: films(60, page, loads > 2 ? ' again' : ''), hasMore: page < 3, maxAge: 0 };
    } },";
    let mut cinema = Cinema::open("section-old", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 1");
    tv.press_to(Key::ArrowDown, "Film 61");
    let_time_pass(tv);

    leave_and_return(tv);
    let place = tile_rect(tv, "Film 61");
    wait_for(tv, "Film 61 again");

    assert!(place.is_some(), "what was there is shown at once");
    assert_eq!(tile_rect(tv, "Film 61 again"), place);
}

#[test]
fn an_old_section_that_cannot_be_loaded_again_stays() {
    let section = "films: { title: 'Films', load: () => {
      loads += 1;
      if (loads > 1) throw new Error('no such server');
      return { items: films(3), maxAge: 0 };
    } },";
    let mut cinema = Cinema::open("section-stays", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");

    leave_and_return(tv);
    let_time_pass(tv);

    assert!(is_shown(tv, "Film 1"));
    assert!(!is_shown(tv, "no such server"));
}

#[test]
fn leaving_a_section_stops_what_it_was_loading() {
    let section = "films: { title: 'Films', load: ({ signal }) => {
      loads += 1;
      if (loads > 1) return { items: [card(`Stopped with ${token}`)] };
      signal.addEventListener('abort', () => { token = 'a signal'; });
      return new Promise(() => {});
    } },";
    let mut cinema = Cinema::open("section-leave", section);
    let tv = &mut cinema.tv;
    let_time_pass(tv);

    leave_and_return(tv);

    wait_for(tv, "Stopped with a signal");
}

#[test]
fn another_language_loads_the_section_again() {
    let section = "films: { title: 'Films', load: () => ({ items: [card(`In ${language}`)], maxAge: 3600 }) },";
    let mut cinema = Cinema::open("section-language", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "In en");

    tv.app().services_mut().settings.general.language = UiLanguage::Russian;
    wait_for(tv, "In ru");
    crate::i18n::apply(UiLanguage::English);

    assert!(!is_shown(tv, "In en"));
}

#[test]
fn another_language_loads_a_section_under_another_screen_again() {
    let section = "films: { title: 'Films', load: () => ({ items: [card(`In ${language}`)], maxAge: 3600 }) },";
    let mut cinema = Cinema::open("section-language-deep", section);
    let tv = &mut cinema.tv;
    choose(tv, "In en");
    let above = tv.app().screen();

    tv.app().services_mut().settings.general.language = UiLanguage::Russian;
    tv.settle();
    tv.back();
    wait_for(tv, "In ru");
    crate::i18n::apply(UiLanguage::English);

    assert!(matches!(above, Screen::PluginPage { .. }), "{above:?}");
    assert!(!is_shown(tv, "In en"));
}

#[test]
fn an_empty_section_says_so() {
    for (name, content) in [("section-empty-grid", "items: []"), ("section-empty-page", "shelves: []")] {
        let section = format!("films: {{ title: 'Films', load: () => ({{ {content} }}) }},");
        let mut cinema = Cinema::open(name, &section);

        wait_for(&mut cinema.tv, &t!("catalog.empty"));
    }
}

#[test]
fn a_phone_shows_the_section_and_changes_its_filter() {
    let section = "films: {
      title: 'Films',
      filters: [{ id: 'genre', title: 'Genre', options: options('All', 'News') }],
      load: ({ filter }) => ({ items: films(30, 1, ` of ${filter.genre}`) }),
    },";

    for (name, device) in [("section-upright", PHONE), ("section-side", PHONE_ON_ITS_SIDE)] {
        let mut cinema = Cinema::on_phone(name, section, device);
        let tv = &mut cinema.tv;
        tap(tv, &t!("rail.sections"));
        tap(tv, "Films");
        wait_for(tv, "Film 1 of all");

        tv.harness.query_by_value("All").unwrap().click();
        tv.settle();
        tap(tv, "News");
        wait_for(tv, "Film 1 of news");

        assert!(!is_shown(tv, "Film 1 of all"), "{name}");
        let tiles = tv.harness.query_all_by_label_contains(" of news").map(|tile| tile.rect().right());
        let widest = tiles.reduce(f32::max);
        assert!(widest.is_some_and(|right| right <= device.size.x), "{name}: {widest:?}");
    }
}
