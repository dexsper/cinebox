//! Right from the side menu into the page of a section on a TV, with a menu that fits on the screen and with one that
//! scrolls.

use super::super::dpad::plugins::stop_at;
use super::*;

/// How many sections the menu has: one that is an entry by itself, or a group that a TV has no room for.
const MENUS: [usize; 2] = [1, 20];

const ROW: &str = "load: () => ({ items: films(5) })";
const FILTER: &str =
    "filters: [{ id: 'genre', title: 'Genre', options: options('All', 'News') }], load: () => ({ items: [] })";
const FILTER_AND_ROW: &str =
    "filters: [{ id: 'genre', title: 'Genre', options: options('All', 'News') }], load: () => ({ items: films(5) })";
const ERROR: &str = "load: () => { throw new Error('no such server'); }";
const LOGIN: &str = "load: () => { throw needsLogin('No token'); }";

/// A page with nothing else on it.
struct Page {
    name: &'static str,

    /// What the section has besides its title.
    code: &'static str,

    /// The title of its first stop, or the option chosen there.
    first: String,
}

fn bare_pages() -> [Page; 4] {
    [
        Page { name: "row", code: ROW, first: "Film 1".to_owned() },
        Page { name: "filter", code: FILTER, first: "All".to_owned() },
        Page { name: "error", code: ERROR, first: t!("common.retry").into_owned() },
        Page { name: "login", code: LOGIN, first: t!("sources.plugin_settings").into_owned() },
    ]
}

/// A plugin with so many sections, all with the same `code`. The last one is open.
fn open_last(name: &str, sections: usize, code: &str) -> Cinema {
    let code: String = (1..=sections).map(|number| section(number, code)).collect();
    let mut cinema = Cinema::new(name, &code);

    if sections > 1 {
        choose(&mut cinema.tv, "Cinema");
    }

    choose(&mut cinema.tv, &format!("Section {sections}"));

    cinema
}

fn section(number: usize, code: &str) -> String {
    format!("s{number}: {{ title: 'Section {number}', {code} }},")
}

/// The entries of the plugin, with the header of their group.
fn plugin_rows(sections: usize) -> Vec<String> {
    let header = (sections > 1).then(|| "Cinema".to_owned());

    header.into_iter().chain((1..=sections).map(|number| format!("Section {number}"))).collect()
}

fn own_rows() -> Vec<String> {
    let rows = ["rail.home", "rail.movies", "rail.cartoons", "rail.tv", "rail.anime", "rail.library"];

    rows.map(|key| crate::i18n::tr(key).into_owned()).to_vec()
}

fn focus_on(tv: &mut Tv, name: &str) {
    let stop = stop_at(tv, name).unwrap_or_else(|| panic!("the D-pad does not stop on {name}"));
    tv.harness.ctx.memory_mut(|memory| memory.request_focus(stop));
    tv.settle();
}

/// Of the tile, button or filter.
fn stop_of(tv: &Tv, name: &str) -> Option<Id> {
    filter_with(tv, name).or_else(|| stop_at(tv, name))
}

fn wait_for_stop(tv: &mut Tv, name: &str) {
    sources::wait_until(tv, name, |tv| stop_of(tv, name).is_some());
    tv.settle();
}

fn rect_of(tv: &Tv, stop: Option<Id>) -> Rect {
    let placed = focus::placed(&tv.harness.ctx).into_iter().find(|placed| Some(placed.id) == stop);

    placed.expect("the stop is on the screen").rect
}

#[test]
fn right_enters_a_bare_page_from_every_row_of_the_menu() {
    for sections in MENUS {
        for Page { name, code, first } in bare_pages() {
            let mut cinema = open_last(&format!("enter-{name}-{sections}"), sections, code);
            let tv = &mut cinema.tv;
            wait_for_stop(tv, &first);
            let expected = stop_of(tv, &first);

            for row in own_rows().into_iter().chain(plugin_rows(sections)) {
                focus_on(tv, &row);
                tv.press(Key::ArrowRight);

                assert_eq!(tv.focused(), expected, "{name} of {sections}, from {row}");
                assert_eq!(tv.focus_problem(), None, "{name} of {sections}, from {row}");
            }
        }
    }
}

#[test]
fn right_stays_in_the_menu_while_the_page_has_nothing_to_stop_on() {
    for sections in MENUS {
        let name = format!("enter-nothing-{sections}");
        let mut cinema = open_last(&name, sections, "load: () => ({ items: [] })");
        let tv = &mut cinema.tv;
        wait_for(tv, &t!("catalog.empty"));

        for row in plugin_rows(sections) {
            focus_on(tv, &row);
            tv.press(Key::ArrowRight);

            assert_eq!(tv.focused_name(), row, "of {sections}");
        }
    }
}

#[test]
fn right_goes_to_the_start_of_the_row_level_with_the_entry() {
    for sections in MENUS {
        let name = format!("enter-level-{sections}");
        let mut cinema = open_last(&name, sections, "load: () => ({ items: films(200) })");
        let tv = &mut cinema.tv;
        wait_for(tv, "Film 1");
        let left = rect_of(tv, stop_at(tv, "Film 1")).left();
        let entry = rect_of(tv, tv.focused());

        tv.press(Key::ArrowRight);

        let tile = rect_of(tv, tv.focused());
        assert!(tile.y_range().intersects(entry.y_range()), "{tile} from {entry}, of {sections}");
        assert!((tile.left() - left).abs() < 1.0, "{tile} is not the first of its row, of {sections}");
    }
}

#[test]
fn right_goes_back_to_where_the_remote_was_when_nothing_is_level() {
    let mut cinema = open_last("enter-again", 20, FILTER_AND_ROW);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    let filter = filter_with(tv, "All");

    tv.press(Key::ArrowRight);
    let at_first = tv.focused();
    tv.press(Key::ArrowDown);
    tv.press(Key::ArrowLeft);
    let in_menu = tv.focused_name();
    tv.press(Key::ArrowRight);

    assert_eq!(at_first, filter);
    assert_eq!(in_menu, "Section 20");
    assert_eq!(tv.focused_name(), "Film 1");
}
