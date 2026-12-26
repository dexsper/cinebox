//! From the tile of a plugin's card to the player and back, wherever the card is shown and on every kind of device.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use cinebox_core::{ListStatus, MediaKind, TmdbId};
use cinebox_plugins::{Card, CardId, CardShape, Origin, TitleKind};
use egui::{Event, Id, Key, Modifiers, PointerButton, Rect, Shape, pos2, vec2};
use egui_kittest::kittest::Queryable;
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::ICON_PLAY_ARROW;
use rust_i18n::t;

use super::Tv;
use super::cards::{Cards, code, live_play, plugin_id};
use super::plugins::{choose, place_of, scroll_to, stop_at, tap, wait_for};
use crate::app::nav::{MediaRef, NavAction, Screen};
use crate::i18n::list_status_label;
use crate::platform::Profile;
use crate::screens::play::WatchCard;
use crate::title::PluginCard;
use crate::ui_tests::sources::{install_plugin, is_painted, services, wait_until};
use crate::ui_tests::support::{DESKTOP, Device, PHONE, PHONE_ON_ITS_SIDE, TV};
use crate::ui_tests::tv::DUNE;
use crate::widgets::lists::status_icon;
use crate::widgets::rail;

/// Enough to be scrolled past on the way to the cards after them.
const FILMS: u32 = 10;

/// Numbers the folders, because the tests run side by side.
static VIEWERS: AtomicU32 = AtomicU32::new(0);

const HEAT: MediaRef = MediaRef { kind: MediaKind::Movie, id: TmdbId::new(2) };

pub(super) const ONE_SOURCE: &str = "";
pub(super) const TWO_SOURCES: &str = "sd: {
  title: 'Example SD',
  match: () => false,
  releases: () => [],
  files: () => [],
  stream: () => ({ url: 'https://cdn.example.com/none.mp4' }),
},";

/// Where the cards are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Section,
    MyLists,
    Home,
}

const DEVICES: [Device; 4] = [TV, DESKTOP, PHONE, PHONE_ON_ITS_SIDE];

/// Someone with a device in hand: a remote on a TV, a finger or a mouse elsewhere.
struct Viewer {
    device: &'static str,
    profile: Profile,
    cards: Cards,
}

/// What a viewer who comes back must find as it was.
#[derive(Debug, PartialEq)]
struct Spot {
    /// `None` without a remote, where it is only a trace of the last press.
    focused: Option<Id>,

    tile: Rect,
}

impl Place {
    const ALL: [Self; 3] = [Self::Section, Self::MyLists, Self::Home];

    fn is_on(self, screen: Screen) -> bool {
        match self {
            Self::Section => matches!(screen, Screen::PluginSection { .. }),
            Self::MyLists => screen == Screen::Library,
            Self::Home => screen == Screen::Home,
        }
    }
}

impl Viewer {
    /// On Home, with the cards of the plugin on "Watching" if `place` is one that shows what is marked.
    fn new(device: &Device, place: Place, sources: &str) -> Self {
        let &Device { name, profile, size } = device;
        let folder = format!("paths-{}", VIEWERS.fetch_add(1, Ordering::Relaxed));
        let mut cards = Cards::on(profile, size, &folder, &extensions(sources), services());

        if place != Place::Section {
            mark_all(&mut cards);
        }

        Self { device: name, profile, cards }
    }

    fn at(device: &Device, place: Place, sources: &str) -> Self {
        let mut viewer = Self::new(device, place, sources);
        viewer.go(place);

        viewer
    }

    fn go(&mut self, place: Place) {
        let is_phone = place_of(&self.cards.tv, &t!("rail.sections")).is_some();

        match place {
            Place::Section => {
                if is_phone {
                    self.press(&t!("rail.sections"));
                }

                self.press("Films");
                wait_for(&mut self.cards.tv, "Film 1");
            }
            Place::MyLists => self.press(&t!("rail.library")),
            Place::Home => self.press(&t!("rail.home")),
        }

        self.check(place);
    }

    fn check(&mut self, place: Place) {
        let screen = self.screen();

        assert!(place.is_on(screen), "{screen:?} for {place:?} on {}", self.device);
    }

    fn press(&mut self, label: &str) {
        if self.profile.is_directional() {
            choose(&mut self.cards.tv, label);
        } else {
            tap(&mut self.cards.tv, label);
        }

        self.cards.tv.settle_fully();
    }

    /// Presses the tile and tells where it was.
    fn press_tile(&mut self, name: &str) -> Spot {
        let tv = &mut self.cards.tv;
        wait_for(tv, name);

        if self.profile.is_directional() {
            let tile = stop_at(tv, name).unwrap();
            tv.focus_on(tile);
            tv.settle_fully();
        } else {
            scroll_to(tv, name);
        }

        let spot = self.spot(name);
        self.press(name);

        spot
    }

    fn click_side(&mut self, button: PointerButton) {
        let tv = &mut self.cards.tv;
        let pos = tv.harness.ctx.content_rect().center();

        for pressed in [true, false] {
            let click = Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
            tv.harness.input_mut().events.push(click);
        }

        tv.settle();
        tv.settle_fully();
    }

    /// Back once, with the time for a page to be there again.
    fn back(&mut self) {
        let key = if self.profile.has_system_back() { Key::BrowserBack } else { Key::Escape };
        self.cards.tv.press(key);
        self.cards.tv.settle_fully();
    }

    /// Goes back to the tile that was at `left`, where it still has to be.
    fn back_to(&mut self, place: Place, name: &str, left: &Spot) {
        self.back();
        self.check(place);
        wait_for(&mut self.cards.tv, name);

        assert_eq!(self.spot(name), *left, "{name} in {place:?} on {}", self.device);
    }

    fn spot(&self, name: &str) -> Spot {
        let tile = self.cards.tv.harness.query_all_by_label(name).last().unwrap().rect();
        let focused = self.cards.tv.focused().filter(|_| self.profile.is_directional());

        Spot { focused, tile }
    }

    fn screen(&mut self) -> Screen {
        self.cards.tv.app().screen()
    }

    /// Lets what plays come to `time`, in seconds, and leaves the player.
    fn watch_to(&mut self, time: f64, duration: f64) {
        self.cards.wait_for_player();
        self.cards.player.run_to(time, duration);
        self.cards.tv.settle();
        self.back();
    }
}

pub(super) fn extensions(sources: &str) -> String {
    format!(
        "sections: {{ films: {{ title: 'Films', load: () => ({{ items: [
          ...Array.from({{ length: {FILMS} }}, (_, index) => ({{ id: `f${{index + 1}}`, title: `Film ${{index + 1}}` }})),
          {{ id: 'air', title: 'On air', play: {{ source: 'live', file: {{ id: 'air', title: 'On air' }} }} }},
          {{ id: 'news', title: 'Evening news' }},
          tmdb.movie(1, {{ title: 'Dune of the plugin' }}),
          tmdb.movie(2, {{ title: 'Heat', play: {{ source: 'live', file: {{ id: 'heat', title: 'Heat' }} }} }}),
        ] }}) }} }},
        sources: {{
          {sources}
          hd: {{
            title: 'Example HD',
            match: (title) => title.id === 'news' && {{ data: null }},
            releases: () => [{{ id: 'dub', title: 'Dubbed' }}, {{ id: 'sub', title: 'Subtitled' }}],
            files: () => [{{ id: 'one', title: 'Part one' }}, {{ id: 'two', title: 'Part two' }}],
            stream: (file) => ({{ url: `https://cdn.example.com/${{file.id}}.mp4` }}),
          }},
          live: {{
            title: 'Live',
            match: () => false,
            screen: () => null,
            files: () => [],
            stream: (file) => ({{ url: `https://cdn.example.com/${{file.id}}.mp4` }}),
          }},
        }},"
    )
}

pub(super) fn own_card(id: &str, title: &str) -> Card {
    Card {
        id: CardId::Own(id.to_owned()),
        title: Some(title.to_owned()),
        poster: None,
        shape: CardShape::Poster,
        note: None,
        play: None,
        origin: Origin::default(),
    }
}

pub(super) fn air_card() -> Card {
    Card { play: Some(live_play()), ..own_card("air", "On air") }
}

pub(super) fn set_status(cards: &mut Cards, card: Card, status: Option<ListStatus>) {
    let card = PluginCard::new(plugin_id(), cards.given(card)).unwrap();

    cards.tv.app().services_mut().set_list_status(&WatchCard::Plugin(Box::new(card)), status);
}

/// The cards of the section that are not of TMDB, as if each was put on "Watching" by hand.
fn mark_all(cards: &mut Cards) {
    let films = (1..=FILMS).map(|number| own_card(&format!("f{number}"), &format!("Film {number}")));

    // The last one marked is the first one shown.
    for card in [own_card("news", "Evening news"), air_card()].into_iter().chain(films) {
        set_status(cards, card, Some(ListStatus::Watching));
    }

    cards.tv.settle_fully();
}

/// Whether the last tile with this name has the icon on it.
fn has_badge(tv: &Tv, name: &str, icon: MaterialIcon) -> bool {
    let Some(tile) = tv.harness.query_all_by_label(name).last().map(|tile| tile.rect()) else { return false };

    let mut shapes = tv.harness.output().shapes.iter().map(|clipped| &clipped.shape);

    shapes.any(|shape| {
        let Shape::Text(text) = shape else { return false };

        text.galley.text() == icon.codepoint && tile.contains(text.pos)
    })
}

fn wait_for_badge(tv: &mut Tv, name: &str, icon: MaterialIcon) {
    wait_until(tv, &format!("the badge on {name}"), |tv| has_badge(tv, name, icon));
}

/// Watches the news through its page, with the source to choose if there are two, and goes back all the way.
fn watch_and_return(viewer: &mut Viewer, place: Place, is_source_asked: bool) {
    let left = viewer.press_tile("Evening news");
    let opened = viewer.screen();
    assert!(matches!(opened, Screen::PluginPage { .. }), "{opened:?} for {place:?} on {}", viewer.device);

    viewer.press(&t!("media.watch"));

    if is_source_asked {
        // Until then it cannot be picked.
        wait_until(&mut viewer.cards.tv, "the source to be found", |tv| is_painted(tv, &t!("sources.found")));
        viewer.press("Example HD");
    }

    viewer.press("Dubbed");
    viewer.press("Part one");
    viewer.cards.wait_for_player();
    assert_eq!(viewer.cards.player.links(), ["https://cdn.example.com/one.mp4"]);

    viewer.back();
    wait_for(&mut viewer.cards.tv, "Part one");
    viewer.back();
    wait_until(&mut viewer.cards.tv, "the files to close", |tv| place_of(tv, "Part one").is_none());
    viewer.back();
    wait_for(&mut viewer.cards.tv, &t!("media.watch"));

    viewer.back_to(place, "Evening news", &left);
}

#[test]
fn back_from_the_player_lands_on_the_tile_that_played() {
    for device in &DEVICES {
        for place in Place::ALL {
            let mut viewer = Viewer::at(device, place, ONE_SOURCE);

            let left = viewer.press_tile("On air");
            viewer.cards.wait_for_player();
            let opened = viewer.screen();

            assert!(matches!(opened, Screen::PluginPlayer { .. }), "{opened:?} for {place:?} on {}", device.name);
            assert_eq!(viewer.cards.player.links(), ["https://cdn.example.com/air.mp4"]);
            viewer.back_to(place, "On air", &left);
        }
    }
}

#[test]
fn a_window_has_back_beside_the_title_in_the_player() {
    let mut viewer = Viewer::at(&DESKTOP, Place::Section, ONE_SOURCE);
    viewer.press_tile("On air");
    viewer.cards.wait_for_player();
    let tv = &mut viewer.cards.tv;
    // The controls show for a while once the mouse moves.
    tv.point_at(pos2(300.0, 300.0));

    tv.harness.get_by_label(&t!("nav.back")).click();
    tv.settle();

    viewer.check(Place::Section);
}

#[test]
fn a_remote_has_no_back_on_screen() {
    let mut viewer = Viewer::at(&TV, Place::Section, ONE_SOURCE);
    assert_eq!(place_of(&viewer.cards.tv, &t!("nav.back")), None);

    viewer.press_tile("On air");
    viewer.cards.wait_for_player();
    assert_eq!(place_of(&viewer.cards.tv, &t!("nav.back")), None);
}

#[test]
fn the_side_buttons_of_a_mouse_go_back_and_forward() {
    let mut viewer = Viewer::at(&DESKTOP, Place::Section, ONE_SOURCE);
    viewer.press_tile("Evening news");

    viewer.click_side(PointerButton::Extra1);
    viewer.check(Place::Section);

    // What is open over the page comes first.
    viewer.press(&t!("nav.settings"));
    viewer.click_side(PointerButton::Extra2);
    viewer.check(Place::Section);

    viewer.click_side(PointerButton::Extra1);
    viewer.check(Place::Section);

    viewer.click_side(PointerButton::Extra2);
    assert!(matches!(viewer.screen(), Screen::PluginPage { .. }));
}

#[test]
fn a_card_with_one_source_is_watched_from_every_place() {
    for device in &DEVICES {
        for place in Place::ALL {
            watch_and_return(&mut Viewer::at(device, place, ONE_SOURCE), place, false);
        }
    }
}

#[test]
fn a_card_with_several_sources_is_watched_from_every_place() {
    for device in &DEVICES {
        for place in Place::ALL {
            watch_and_return(&mut Viewer::at(device, place, TWO_SOURCES), place, true);
        }
    }
}

#[test]
fn a_title_of_tmdb_in_a_section_opens_its_page_or_plays() {
    for device in &DEVICES {
        let mut viewer = Viewer::at(device, Place::Section, ONE_SOURCE);

        let dune = viewer.press_tile("Dune of the plugin");
        assert_eq!(viewer.screen(), Screen::Media { kind: DUNE.kind, id: DUNE.id }, "{}", device.name);
        viewer.back_to(Place::Section, "Dune of the plugin", &dune);

        let heat = viewer.press_tile("Heat");
        viewer.cards.wait_for_player();
        assert_eq!(viewer.screen(), Screen::Player { kind: HEAT.kind, id: HEAT.id }, "{}", device.name);
        viewer.back_to(Place::Section, "Heat", &heat);
    }
}

#[test]
fn left_of_the_page_of_a_card_is_the_menu_at_the_section_it_was_opened_from() {
    let mut viewer = Viewer::at(&TV, Place::Section, ONE_SOURCE);
    viewer.press_tile("Evening news");
    let tv = &mut viewer.cards.tv;
    // The first press on a new page only shows where the D-pad is.
    tv.press(Key::ArrowLeft);
    let on_page = tv.focused();

    tv.press(Key::ArrowLeft);
    tv.settle_fully();
    assert_eq!(tv.focused_name(), "Films");

    tv.press(Key::ArrowRight);
    assert_eq!(tv.focused(), on_page);
    assert!(matches!(viewer.screen(), Screen::PluginPage { .. }));
}

#[test]
fn up_and_down_a_short_page_do_not_lead_into_the_menu() {
    // The search field in the middle of a wide window is far from the page's only button.
    let wide = Device { size: vec2(1920.0, 1080.0), ..DESKTOP };

    for device in [TV, DESKTOP, wide] {
        let mut viewer = Viewer::at(&device, Place::Section, ONE_SOURCE);
        viewer.press_tile("Evening news");
        let tv = &mut viewer.cards.tv;
        let mut press = |arrow| {
            tv.press(arrow);
            tv.settle_fully();
            assert!(!rail::focused(&tv.harness.ctx), "{} {:?} {arrow:?}", device.name, device.size);

            tv.focused()
        };

        // The first press on a new page only shows where the D-pad is.
        let on_page = press(Key::ArrowDown);
        assert_eq!(press(Key::ArrowDown), on_page);
        assert_ne!(press(Key::ArrowUp), on_page, "to the search field");
        assert_eq!(press(Key::ArrowDown), on_page);
    }
}

#[test]
fn a_mark_set_on_the_page_of_a_card_is_on_its_tile_everywhere() {
    let planned = status_icon(ListStatus::Planned);

    for device in &DEVICES {
        let mut viewer = Viewer::at(device, Place::Section, ONE_SOURCE);
        assert!(!has_badge(&viewer.cards.tv, "Evening news", planned));

        viewer.press_tile("Evening news");
        viewer.press(&t!("library.add"));
        viewer.press(&list_status_label(ListStatus::Planned));
        viewer.back();
        // The first Back may only have closed the lists.
        if matches!(viewer.screen(), Screen::PluginPage { .. }) {
            viewer.back();
        }

        wait_for_badge(&mut viewer.cards.tv, "Evening news", planned);
        assert!(!has_badge(&viewer.cards.tv, "On air", planned), "{}", device.name);

        viewer.go(Place::Home);
        wait_for_badge(&mut viewer.cards.tv, "Evening news", planned);

        viewer.go(Place::MyLists);
        viewer.press(&format!("{} 1", list_status_label(ListStatus::Planned)));
        wait_for_badge(&mut viewer.cards.tv, "Evening news", planned);
    }
}

#[test]
fn a_card_that_was_watched_is_on_home_without_a_restart() {
    for device in &DEVICES {
        let mut viewer = Viewer::new(device, Place::Section, ONE_SOURCE);
        assert_eq!(place_of(&viewer.cards.tv, &t!("home.recently_watched")), None);
        viewer.go(Place::Section);

        viewer.press_tile("On air");
        viewer.watch_to(90.0, 3_600.0);

        wait_for_badge(&mut viewer.cards.tv, "On air", status_icon(ListStatus::Watching));
        viewer.go(Place::Home);
        wait_for(&mut viewer.cards.tv, &t!("home.recently_watched"));
        let is_on_both = |tv: &mut Tv| tv.harness.query_all_by_label("On air").count() == 2;
        wait_until(&mut viewer.cards.tv, "the card on both shelves", is_on_both);

        viewer.press_tile("On air");
        let player = Arc::clone(&viewer.cards.player);
        wait_until(&mut viewer.cards.tv, "the second playback", |_| player.places().len() == 2);
        assert_eq!(viewer.cards.player.places(), [0.0, 90.0], "{}", device.name);
    }
}

#[test]
fn a_card_taken_off_the_lists_keeps_the_mark_of_a_watched_one() {
    let mut viewer = Viewer::at(&DEVICES[0], Place::Section, ONE_SOURCE);
    viewer.press_tile("On air");
    viewer.watch_to(90.0, 3_600.0);

    set_status(&mut viewer.cards, air_card(), None);

    wait_for_badge(&mut viewer.cards.tv, "On air", ICON_PLAY_ARROW);
}

#[test]
fn a_title_of_tmdb_that_a_plugin_played_is_on_my_lists_as_one_of_tmdb() {
    let mut viewer = Viewer::at(&DEVICES[0], Place::Section, ONE_SOURCE);
    viewer.press_tile("Heat");
    viewer.watch_to(90.0, 9_300.0);
    viewer.go(Place::MyLists);

    viewer.press_tile("Heat");

    assert_eq!(viewer.screen(), Screen::Media { kind: HEAT.kind, id: HEAT.id });
}

/// A new version has the source under another name. The cards that are kept still name the old one.
fn rename_the_source(cards: &mut Cards) {
    let extensions = extensions(ONE_SOURCE);
    let renamed = extensions.replace("live: {", "air: {").replace("source: 'live'", "source: 'air'");
    assert_ne!(renamed, extensions);

    install_plugin(&mut cards.tv, &code(&renamed).replace("1.0.0", "1.1.0"));
    cards.tv.settle();
}

#[test]
fn a_card_whose_source_went_with_an_update_opens_its_page() {
    for place in [Place::MyLists, Place::Home] {
        let mut viewer = Viewer::at(&DEVICES[0], place, ONE_SOURCE);
        rename_the_source(&mut viewer.cards);

        viewer.press_tile("On air");

        let opened = viewer.screen();
        assert!(matches!(opened, Screen::PluginPage { .. }), "{opened:?} for {place:?}");
        // "Example HD" is there, but does not have the card.
        viewer.press(&t!("media.watch"));
        assert!(matches!(viewer.screen(), Screen::PluginSource { .. }), "{:?} for {place:?}", viewer.screen());
        assert_eq!(viewer.cards.player.links(), Vec::<String>::new());
    }
}

#[test]
fn a_title_of_tmdb_whose_source_went_with_an_update_opens_our_page() {
    let mut viewer = Viewer::new(&DEVICES[0], Place::Section, ONE_SOURCE);
    let heat = Card { id: CardId::Tmdb { kind: TitleKind::Movie, id: HEAT.id.get() }, ..air_card() };
    let heat = Box::new(viewer.cards.given(heat));
    rename_the_source(&mut viewer.cards);

    let ctx = viewer.cards.tv.harness.ctx.clone();
    viewer.cards.tv.app().act(NavAction::OpenCard { plugin: plugin_id(), card: heat }, &ctx);
    viewer.cards.tv.settle();

    assert_eq!(viewer.screen(), Screen::Media { kind: HEAT.kind, id: HEAT.id });
}
