//! The side menu with the sections of a plugin on a TV.

use std::sync::Arc;

use cinebox_plugins::PluginId;
use egui::Key;
use rust_i18n::t;

use super::Tv;
use super::plugins::{choose, place_of, wait_for};
use crate::app::nav::Screen;
use crate::services::db_block_on;
use crate::services::plugins::{Change, change};
use crate::ui_tests::plugins::Folder;
use crate::ui_tests::sources::{install_plugin, services};
use crate::widgets::search;

/// Removed with the folder of the plugin.
struct Menu {
    tv: Tv,
    _folder: Folder,
}

impl Menu {
    /// The app on Home with a plugin that has these sections.
    fn with_sections(name: &str, titles: &[&str]) -> Self {
        let folder = Folder::new(name);
        let mut services = services();
        services.plugins = crate::services::plugins::Plugins::new(Some(folder.0.clone()));

        let mut tv = Tv::new(services);
        install_plugin(&mut tv, &plugin(titles));
        wait_for(&mut tv, titles.first().filter(|_| titles.len() == 1).unwrap_or(&"Cinema"));

        Self { tv, _folder: folder }
    }
}

fn plugin(titles: &[&str]) -> String {
    let sections = titles.iter().enumerate().map(|(number, title)| {
        format!("s{number}: {{ title: '{title}', icon: 'live_tv', load: () => ({{ items: [] }}) }},")
    });
    let sections: String = sections.collect();

    format!(
        "import {{ definePlugin }} from 'cinebox';
        export default definePlugin({{
          id: 'com.example.cinema', name: 'Cinema', version: '1.0.0', api: 1, hosts: [],
          extensions: {{ sections: {{ {sections} }} }},
        }});"
    )
}

/// The names of the menu's rows from top to bottom, as the D-pad finds them. The D-pad has to be on the menu.
fn rows(tv: &mut Tv) -> Vec<String> {
    tv.press_to(Key::ArrowUp, &t!("rail.home"));
    let mut rows = vec![tv.focused_name()];

    loop {
        tv.press(Key::ArrowDown);
        tv.settle_fully();
        let row = tv.focused_name();

        if rows.contains(&row) {
            return rows;
        }

        rows.push(row);
    }
}

/// Puts the D-pad on the menu.
fn choose_home(tv: &mut Tv) {
    choose(tv, &t!("rail.home"));
    tv.settle_fully();
}

/// Below the menu, at the end of the rail.
fn settings() -> String {
    t!("nav.settings").into_owned()
}

fn own_rows() -> Vec<String> {
    let own = ["rail.home", "rail.movies", "rail.cartoons", "rail.tv", "rail.anime", "rail.library"];

    own.map(|key| crate::i18n::tr(key).into_owned()).to_vec()
}

#[test]
fn a_single_section_is_an_entry_below_the_apps_own() {
    let mut menu = Menu::with_sections("menu-one", &["Channels"]);
    let tv = &mut menu.tv;
    choose_home(tv);

    let rows = rows(tv);

    assert_eq!(rows, [own_rows(), vec![String::from("Channels"), settings()]].concat());
}

#[test]
fn an_entry_of_a_plugin_opens_its_section() {
    let mut menu = Menu::with_sections("menu-open", &["Channels"]);
    let tv = &mut menu.tv;
    choose_home(tv);

    tv.press_to(Key::ArrowDown, "Channels");
    tv.press(Key::Enter);

    assert!(matches!(tv.app().screen(), Screen::PluginSection { .. }));
    assert_eq!(tv.focused_name(), "Channels");
}

#[test]
fn a_group_shows_its_sections_once_it_is_opened() {
    let mut menu = Menu::with_sections("menu-group", &["Films", "Shows"]);
    let tv = &mut menu.tv;
    choose_home(tv);
    let closed = rows(tv);
    tv.press_to(Key::ArrowUp, "Cinema");

    tv.press(Key::Enter);

    let open = rows(tv);
    assert_eq!(closed, [own_rows(), vec![String::from("Cinema"), settings()]].concat());
    let group = ["Cinema", "Films", "Shows"].map(String::from).to_vec();
    assert_eq!(open, [own_rows(), group, vec![settings()]].concat());
}

#[test]
fn back_opens_the_closed_group_of_the_section() {
    let mut menu = Menu::with_sections("menu-back", &["Films", "Shows"]);
    let tv = &mut menu.tv;
    choose_home(tv);
    tv.press_to(Key::ArrowDown, "Cinema");
    tv.press(Key::Enter);
    tv.press_to(Key::ArrowDown, "Shows");
    tv.press(Key::Enter);
    tv.press_to(Key::ArrowUp, "Cinema");
    tv.press(Key::Enter);
    let [search, _] = search::stop_ids();
    tv.focus_on(search);

    tv.back();

    assert_eq!(tv.focused_name(), "Shows");
    assert!(matches!(tv.app().screen(), Screen::PluginSection { .. }));
}

#[test]
fn back_leaves_the_section_of_a_plugin_that_was_turned_off() {
    let mut menu = Menu::with_sections("menu-gone", &["Channels"]);
    let tv = &mut menu.tv;
    choose(tv, "Channels");
    let registry = Arc::clone(tv.app().services_mut().plugins.registry().unwrap());
    let turn_off = Change::TurnOff(PluginId::parse("com.example.cinema").unwrap());
    db_block_on(change(registry, turn_off)).unwrap();
    tv.settle();

    tv.back();

    assert_eq!(tv.app().screen(), Screen::Home);
}

/// The D-pad is on the menu, with far more entries than fit.
fn long_menu(name: &str) -> Menu {
    let titles: Vec<_> = (1..=20).map(|number| format!("Section {number}")).collect();
    let titles: Vec<_> = titles.iter().map(String::as_str).collect();
    let mut menu = Menu::with_sections(name, &titles);
    let tv = &mut menu.tv;
    choose_home(tv);
    tv.press_to(Key::ArrowDown, "Cinema");
    tv.press(Key::Enter);
    tv.settle_fully();

    menu
}

#[test]
fn settings_stay_in_place_below_a_long_menu() {
    let mut menu = long_menu("menu-settings");
    let tv = &mut menu.tv;
    let place = place_of(tv, &settings());

    tv.press_to(Key::ArrowDown, &settings());
    tv.settle_fully();
    assert_eq!(tv.focus_problem(), None);
    assert_eq!(place_of(tv, &settings()), place);

    tv.press(Key::ArrowUp);
    assert_eq!(tv.focused_name(), "Section 20");
}

#[test]
fn a_long_menu_scrolls_to_the_focused_entry() {
    let mut menu = long_menu("menu-long");
    let tv = &mut menu.tv;

    tv.press_to(Key::ArrowDown, "Section 20");
    tv.settle_fully();
    let at_the_end = tv.focus_problem();
    tv.press_to(Key::ArrowUp, &t!("rail.home"));
    tv.settle_fully();

    assert_eq!(at_the_end, None);
    assert_eq!(tv.focus_problem(), None);
}
