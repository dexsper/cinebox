//! My lists with cards of plugins among the titles of TMDB, on every kind of screen.

use std::mem;

use cinebox_core::{CatalogItem, LibraryList, ListStatus, MediaKind, Section, TmdbId};
use cinebox_plugins::CardShape;
use egui::Rect;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use rust_i18n::t;

use super::support::{self, DESKTOP, DEVICES, Device, offline_services};
use crate::app::nav::NavAction;
use crate::screens::LibraryScreen;
use crate::screens::play::WatchCard;
use crate::services::Services;
use crate::services::plugins::Plugins;
use crate::services::plugins::tests::TestPlugin;
use crate::title::{PluginCard, plugin_card};

/// Rounding of the layout.
const SLACK: f32 = 0.1;

struct Page {
    services: Services,
    screen: LibraryScreen,
    action: Option<NavAction>,
}

/// The page with the list "Watching" open.
fn page(device: Device, services: Services) -> Harness<'static, Page> {
    let state = Page { services, screen: LibraryScreen::default(), action: None };

    support::page(device, state, |ui, theme, page| {
        let action = page.screen.ui(ui, &page.services, theme);
        page.action = action.or(page.action.take());
    })
}

/// Installs the plugin that the cards of [`plugin_card`] are from. The name of the test has to differ from the others.
fn install(services: &mut Services, test: &str, name: &str) -> TestPlugin {
    let code = format!(
        "import {{ definePlugin }} from 'cinebox';
        export default definePlugin({{
          id: 'test.films', name: '{name}', version: '1.0.0', api: 1, hosts: [],
          extensions: {{ search: {{ all: {{ title: 'All', find: () => ({{ items: [] }}) }} }} }},
        }});"
    );
    let mut installed = TestPlugin::with_code(test, &code);
    installed.plugins.poll(&services.settings);
    assert!(!installed.plugins.refresh_sections(), "it has none");
    services.plugins = mem::replace(&mut installed.plugins, Plugins::new(None));

    installed
}

fn film(id: u32) -> WatchCard {
    let title = format!("Film {id}");
    let item = CatalogItem {
        id: TmdbId::new(id),
        kind: MediaKind::Movie,
        title,
        year: Some(2021),
        vote: None,
        poster_path: None,
    };

    WatchCard::Tmdb { item, section: Section::Movies }
}

fn card(item: &str) -> WatchCard {
    WatchCard::Plugin(Box::new(plugin_card(item)))
}

fn watch(services: &mut Services, cards: impl IntoIterator<Item = WatchCard>) {
    for card in cards {
        services.library.set_status(&card, Some(ListStatus::Watching));
    }
}

fn buttons(harness: &Harness<'_, Page>) -> Vec<(String, Rect)> {
    let buttons = harness.query_all_by_role(Role::Button);

    buttons.map(|button| (button.accesskit_node().label().unwrap_or_default(), button.rect())).collect()
}

/// The names of the buttons below the lists: the chips of the filter, then the tiles.
fn below_the_lists(harness: &Harness<'_, Page>) -> Vec<String> {
    let names = buttons(harness).into_iter().map(|(name, _)| name);

    names.skip(LibraryList::ALL.len()).collect()
}

fn sections() -> Vec<String> {
    let sections = Section::ALL.map(|section| crate::i18n::section_title(section).into_owned());

    [vec![t!("library.all").into_owned()], sections.to_vec()].concat()
}

fn with_sections(rest: &[&str]) -> Vec<String> {
    [sections(), rest.iter().map(ToString::to_string).collect()].concat()
}

fn click(harness: &mut Harness<'_, Page>, name: &str) {
    harness.get_by_role_and_label(Role::Button, name).click();
    harness.run_steps(3);
}

#[test]
fn without_cards_there_is_no_filter_by_plugin() {
    for device in DEVICES {
        let Device { name, .. } = device;
        let mut services = offline_services();
        let _plugin = install(&mut services, &format!("lists-no-cards-{}", name.replace(' ', "-")), "Films of a test");
        watch(&mut services, [film(1)]);

        let harness = page(device, services);

        assert_eq!(below_the_lists(&harness), with_sections(&["Film 1"]), "{name}");
    }
}

#[test]
fn a_plugin_with_cards_is_offered_by_its_name() {
    for device in DEVICES {
        let Device { name, .. } = device;
        let mut services = offline_services();
        let _plugin = install(&mut services, &format!("lists-name-{}", name.replace(' ', "-")), "Films of a test");
        watch(&mut services, [film(1), card("a"), film(2)]);

        let harness = page(device, services);

        let expected = with_sections(&["Films of a test", "Film 2", "Card a", "Film 1"]);
        assert_eq!(below_the_lists(&harness), expected, "{name}");
    }
}

#[test]
fn a_plugin_that_was_removed_keeps_its_cards_and_is_offered_by_its_id() {
    let mut services = offline_services();
    watch(&mut services, [film(1), card("a")]);

    let harness = page(DESKTOP, services);

    assert_eq!(below_the_lists(&harness), with_sections(&["test.films", "Card a", "Film 1"]));
}

#[test]
fn a_picked_plugin_leaves_only_its_cards() {
    let mut services = offline_services();
    watch(&mut services, [film(1), card("a"), film(2)]);
    let mut harness = page(DESKTOP, services);
    let watching = t!("library.watching");
    assert!(harness.query_by_label(&format!("{watching} 3")).is_some());

    click(&mut harness, "test.films");

    assert_eq!(below_the_lists(&harness), with_sections(&["test.films", "Card a"]));
    assert!(harness.query_by_label(&format!("{watching} 1")).is_some());
}

#[test]
fn a_picked_section_has_titles_of_tmdb_only() {
    let mut services = offline_services();
    watch(&mut services, [film(1), card("a")]);
    let mut harness = page(DESKTOP, services);

    click(&mut harness, &crate::i18n::section_title(Section::Movies));

    assert_eq!(below_the_lists(&harness), with_sections(&["test.films", "Film 1"]));
}

#[test]
fn a_list_without_cards_of_the_picked_plugin_is_empty_and_still_has_the_filter() {
    let mut services = offline_services();
    watch(&mut services, [film(1), card("a")]);
    services.library.set_status(&film(2), Some(ListStatus::Planned));
    let mut harness = page(DESKTOP, services);
    click(&mut harness, "test.films");

    click(&mut harness, &format!("{} 0", t!("library.planned")));

    assert_eq!(below_the_lists(&harness), with_sections(&["test.films"]));
    assert!(harness.query_by_label(&t!("library.empty_hint")).is_some());
}

#[test]
fn a_mark_changed_under_the_open_list_shows_at_once() {
    let mut services = offline_services();
    watch(&mut services, [film(1), card("a")]);
    let mut harness = page(DESKTOP, services);

    harness.state_mut().services.library.set_status(&film(2), Some(ListStatus::Watching));
    harness.state_mut().services.library.set_status(&card("a"), Some(ListStatus::Dropped));
    harness.step();

    assert_eq!(below_the_lists(&harness), with_sections(&["test.films", "Film 2", "Film 1"]));
    assert!(harness.query_by_label(&format!("{} 1", t!("library.dropped"))).is_some());
}

#[test]
fn a_plugin_that_lost_its_last_card_gives_way_to_all_titles() {
    let mut services = offline_services();
    watch(&mut services, [film(1), card("a")]);
    let mut harness = page(DESKTOP, services);
    click(&mut harness, "test.films");

    harness.state_mut().services.library.set_status(&card("a"), None);
    harness.step();

    assert_eq!(below_the_lists(&harness), with_sections(&["Film 1"]));
}

#[test]
fn pressing_a_card_opens_what_its_plugin_gave() {
    let live = PluginCard { note: Some(String::from("Live")), shape: CardShape::Wide, ..plugin_card("a") };
    let mut services = offline_services();
    watch(&mut services, [WatchCard::Plugin(Box::new(live.clone()))]);
    let mut harness = page(DESKTOP, services);

    click(&mut harness, "Card a");

    let expected = NavAction::OpenCard { plugin: live.plugin.clone(), card: Box::new(live.to_card()) };
    assert_eq!(harness.state().action, Some(expected));
}

#[test]
fn pressing_a_title_opens_its_page() {
    let mut services = offline_services();
    watch(&mut services, [film(1), card("a")]);
    let mut harness = page(DESKTOP, services);

    click(&mut harness, "Film 1");

    let WatchCard::Tmdb { item, .. } = film(1) else { unreachable!() };
    assert_eq!(harness.state().action, Some(NavAction::OpenMedia { item }));
}

#[test]
fn titles_and_cards_of_any_shape_are_tiles_of_one_size() {
    let shapes = [CardShape::Wide, CardShape::Poster, CardShape::Square].into_iter().enumerate();
    let cards = shapes.map(|(number, shape)| PluginCard { shape, ..plugin_card(&number.to_string()) });
    let cards: Vec<_> = cards.map(|card| WatchCard::Plugin(Box::new(card))).collect();

    for device in DEVICES {
        let Device { name, .. } = device;
        let mut services = offline_services();
        // The first tile, which gives a grid its shape, is that of a wide card.
        watch(&mut services, [film(1)].into_iter().chain(cards.iter().rev().cloned()));

        let harness = page(device, services);

        let is_tile = |label: &str| label.starts_with("Card") || label.starts_with("Film");
        let tiles: Vec<_> = buttons(&harness).into_iter().filter(|(label, _)| is_tile(label)).collect();
        let size = tiles[0].1.size();
        assert_eq!(tiles.len(), 4, "{name}");
        assert!(tiles.iter().all(|(_, tile)| (tile.size() - size).length() < SLACK), "{name}: {tiles:?}");
    }
}

#[test]
fn the_chip_of_a_plugin_with_a_long_name_fits_the_screen() {
    for device in DEVICES {
        let Device { name, size, .. } = device;
        let mut services = offline_services();
        let test = format!("lists-long-{}", name.replace(' ', "-"));
        let _plugin = install(&mut services, &test, &"Channels ".repeat(7));
        watch(&mut services, [card("a")]);

        let harness = page(device, services);

        let screen = Rect::from_min_size(egui::Pos2::ZERO, size).expand(SLACK).x_range();
        let buttons = buttons(&harness);
        let chip = buttons.iter().find(|(label, _)| label.starts_with("Channels")).unwrap();
        let first = &buttons[LibraryList::ALL.len()];
        assert!(screen.contains(chip.1.left()) && screen.contains(chip.1.right()), "{name}: {chip:?}");
        assert!((chip.1.height() - first.1.height()).abs() < SLACK, "{name}: {chip:?} next to {first:?}");
    }
}
