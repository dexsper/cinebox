//! What becomes of an old section when the user comes back to it.
//!
//! Every section here is old as soon as it is there. `loads` counts how often it was loaded from the first page on, and
//! what it gives after the first time says "again".

use egui::vec2;

use super::*;
use crate::ui_tests::support::DESKTOP;

/// Over the whole of a large screen.
const LARGE_WINDOW: Device = Device { size: vec2(2_560.0, 1_440.0), ..DESKTOP };

/// Opens the title that the D-pad is on, and comes back from it.
fn look_at_title(tv: &mut Tv) {
    tv.press(Key::Enter);
    assert!(matches!(tv.app().screen(), Screen::PluginPage { .. }), "{:?}", tv.app().screen());
    tv.back();
}

/// A scroll to the tile with the focus ends within a pixel of its place.
fn assert_no_jump(top: f32, tile: Option<Rect>) {
    let now = tile.unwrap().top();

    assert!((now - top).abs() < 1.0, "from {top} to {now}");
}

#[test]
fn a_long_section_loads_only_its_first_pages_again() {
    let sections = "
      films: { title: 'Films', load: ({ page }) => {
        loads += 1;
        return { items: films(60, page, loads > 5 ? ' again' : ''), hasMore: page < 5, maxAge: 0 };
      } },
      shows: { title: 'Shows', load: () => ({ items: [card(`${loads} pages`)], maxAge: 0 }) },";
    let mut cinema = Cinema::new("old-long", sections);
    let tv = &mut cinema.tv;
    choose(tv, "Cinema");
    open_entry(tv, Key::ArrowDown, "Films");
    wait_for(tv, "Film 1");
    tv.press_until(Key::ArrowRight, "the page", |tv| !is_in_menu(tv));
    tv.press_to(Key::ArrowDown, "Film 289");
    tv.press_to(Key::ArrowUp, "Film 1");

    open_entry(tv, Key::ArrowDown, "Shows");
    wait_for(tv, "5 pages");
    open_entry(tv, Key::ArrowUp, "Films");
    wait_for(tv, "Film 1 again");
    let_time_pass(tv);
    open_entry(tv, Key::ArrowDown, "Shows");

    wait_for(tv, "8 pages");
}

#[test]
fn someone_far_down_keeps_the_list_until_he_is_up_again() {
    let section = "films: { title: 'Films', load: ({ page }) => {
      if (page === 1) loads += 1;
      return { items: films(60, page, loads > 1 ? ' again' : ''), hasMore: page < 5, maxAge: 0 };
    } },";
    let mut cinema = Cinema::open("old-deep", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 1");
    tv.press_to(Key::ArrowDown, "Film 289");
    let_time_pass(tv);
    let place = tile_rect(tv, "Film 289");

    look_at_title(tv);
    let_time_pass(tv);
    let is_kept = tv.focused_name() == "Film 289" && tile_rect(tv, "Film 289") == place;
    tv.press_to(Key::ArrowUp, "Film 1 again");
    let_time_pass(tv);

    assert!(is_kept);
    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn a_page_that_cannot_be_loaded_again_costs_nothing() {
    let section = "films: { title: 'Films', load: ({ page }) => {
      if (page === 1) loads += 1;
      if (loads > 1 && page === 2) throw new Error('no such server');
      return { items: films(60, page, loads > 1 ? ' again' : ''), hasMore: page < 3, maxAge: 0 };
    } },";
    let mut cinema = Cinema::open("old-broken", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 1");
    tv.press_to(Key::ArrowDown, "Film 61");
    let_time_pass(tv);
    let before = (tv.focused(), tile_rect(tv, "Film 61"));

    look_at_title(tv);
    let_time_pass(tv);

    assert_eq!((tv.focused(), tile_rect(tv, "Film 61")), before);
    assert!(!is_shown(tv, "no such server"));
    tv.press_to(Key::ArrowDown, "Film 115");
}

#[test]
fn the_user_stays_at_his_title_when_new_ones_come_before_it() {
    let section = "films: { title: 'Films', load: async ({ page }) => {
      if (page === 1) loads += 1;
      if (loads === 1) return { items: films(60, page), hasMore: page < 5, maxAge: 0 };
      await pause(100);
      const added = page === 1 ? films(25, 50) : [];
      return { items: [...added, ...films(60, page, ' again')], hasMore: page < 5, maxAge: 0 };
    } },";
    let mut cinema = Cinema::open("old-grown", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 1");
    tv.press_to(Key::ArrowDown, "Film 61");
    let_time_pass(tv);
    let top = tile_rect(tv, "Film 61").unwrap().top();

    look_at_title(tv);
    wait_for(tv, "Film 61 again");
    let_time_pass(tv);

    assert_eq!(tv.focused_name(), "Film 61 again");
    assert_no_jump(top, tile_rect(tv, "Film 61 again"));
    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn a_title_that_has_moved_past_the_first_pages_is_loaded_too() {
    let section = "films: { title: 'Films', load: async ({ page }) => {
      if (page === 1) loads += 1;
      if (loads === 1) return { items: films(60, page), hasMore: page < 5, maxAge: 0 };
      await pause(100);
      const items = page === 1 ? films(60, 9) : films(60, page - 1, ' again');
      return { items, hasMore: page < 6, maxAge: 0 };
    } },";
    let mut cinema = Cinema::open("old-moved", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 1");
    tv.press_to(Key::ArrowDown, "Film 121");
    let_time_pass(tv);
    let top = tile_rect(tv, "Film 121").unwrap().top();

    look_at_title(tv);
    wait_for(tv, "Film 121 again");
    let_time_pass(tv);

    assert_eq!(tv.focused_name(), "Film 121 again");
    assert_no_jump(top, tile_rect(tv, "Film 121 again"));
}

#[test]
fn whoever_is_at_the_top_sees_what_is_new() {
    let section = "films: { title: 'Films', load: () => {
      loads += 1;
      return { items: loads > 1 ? [...films(5, 50), ...films(60)] : films(60), maxAge: 0 };
    } },";
    let mut cinema = Cinema::open("old-top", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    let first = tile_rect(tv, "Film 1");

    leave_and_return(tv);
    wait_for(tv, "Film 246");

    assert!(first.is_some());
    assert_eq!(tile_rect(tv, "Film 246"), first);
}

#[test]
fn on_shelves_the_focus_goes_with_its_title() {
    let section = "films: { title: 'Films', load: async () => {
      loads += 1;
      if (loads === 1) return { shelves: [{ id: 'new', title: 'New', items: films(30) }], maxAge: 0 };
      await pause(100);
      return {
        shelves: [
          { id: 'top', title: 'Top', items: films(30, 50) },
          { id: 'new', title: 'New', items: [...films(3, 60), ...films(30, 1, ' again')] },
        ],
        maxAge: 0,
      };
    } },";
    let mut cinema = Cinema::open("old-shelves", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 20");
    let_time_pass(tv);

    look_at_title(tv);
    wait_for(tv, "Film 20 again");
    let_time_pass(tv);

    assert_eq!(tv.focused_name(), "Film 20 again");
    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn without_the_chosen_option_the_section_begins_at_its_top() {
    let section = "films: {
      title: 'Films',
      filters: () => {
        loads += 1;
        return [{ id: 'genre', title: 'Genre', options: loads > 1 ? options('All') : options('All', 'News') }];
      },
      load: ({ filter }) => ({ items: films(60, 1, ` of ${filter.genre}`), maxAge: 0 }),
    },";
    let mut cinema = Cinema::open("old-option", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1 of all");
    let first = tile_rect(tv, "Film 1 of all");
    tv.press_to(Key::ArrowRight, "Film 1 of all");
    change_filter(tv, "All", "News");
    wait_for(tv, "Film 1 of news");
    tv.press_to(Key::ArrowDown, "Film 49 of news");

    look_at_title(tv);
    wait_for(tv, "Film 1 of all");
    let_time_pass(tv);
    let first_again = tile_rect(tv, "Film 1 of all");
    tv.press(Key::ArrowDown);

    assert_eq!(first_again, first);
    assert_eq!(tv.focus_problem(), None, "the arrows go on from what is on the screen");
}

/// An old section whose page `page` has `cards` of JavaScript. What it gives after the first time says "again".
fn old_pages(cards: &str) -> String {
    format!(
        "films: {{ title: 'Films', load: ({{ page }}) => {{
          if (page === 1) loads += 1;
          return {{ items: films({cards}, page, loads > 1 ? ' again' : ''), hasMore: page < 30, maxAge: 0 }};
        }} }},"
    )
}

/// A plugin that leaves out what it cannot play may have next to nothing on its first pages. The grid loads on by itself
/// until the screen is full, and then the first three pages hold only a part of what is near the view.
#[test]
fn an_old_section_that_begins_with_small_pages_is_loaded_again() {
    let mut cinema = Cinema::open("old-first-pages", &old_pages("page < 4 ? 1 : 60"));
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    let_time_pass(tv);

    leave_and_return(tv);

    wait_for(tv, "Film 1 again");
}

/// All pages are small.
#[test]
fn an_old_section_with_small_pages_is_loaded_again() {
    let mut cinema = Cinema::open("old-small", &old_pages("4"));
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    let_time_pass(tv);

    leave_and_return(tv);

    wait_for(tv, "Film 1 again");
}

/// The same with ten cards on a page, in a window over the whole of a large screen.
#[test]
fn an_old_section_in_a_large_window_is_loaded_again() {
    let mut cinema = Cinema::on_phone("old-large", &old_pages("10"), LARGE_WINDOW);
    let tv = &mut cinema.tv;
    tap(tv, "Films");
    wait_for(tv, "Film 1");
    let_time_pass(tv);

    tap(tv, &t!("rail.home"));
    assert_eq!(tv.app().screen(), Screen::Home);
    tap(tv, "Films");

    wait_for(tv, "Film 1 again");
}

/// There is room for all sixteen titles, but only the first twelve pages are asked for, and no title is missing.
#[test]
fn pages_with_next_to_nothing_on_them_are_not_all_loaded_again() {
    let section = "films: { title: 'Films', load: ({ page }) => {
      loads += 1;
      return { items: films(1, page, ` of load ${loads}`), hasMore: page < 16, maxAge: 0 };
    } },";
    let mut cinema = Cinema::on_phone("old-nearly-empty", section, LARGE_WINDOW);
    let tv = &mut cinema.tv;
    tap(tv, "Films");
    wait_for(tv, "Film 16 of load 16");

    tap(tv, &t!("rail.home"));
    tap(tv, "Films");
    wait_for(tv, "Film 12 of load 28");
    let_time_pass(tv);

    assert!((1..=12).all(|page| is_shown(tv, &format!("Film {page} of load {}", 16 + page))));
    assert!((13..=16).all(|page| is_shown(tv, &format!("Film {page} of load {page}"))));
}

/// What the section gives after the first time is `later`.
fn slowly_changed(name: &str, later: &str) -> Cinema {
    let section = format!(
        "films: {{ title: 'Films', load: async () => {{
          loads += 1;
          if (loads === 1) return {{ items: films(60), maxAge: 0 }};
          await pause(100);
          return {{ items: {later}, maxAge: 0 }};
        }} }},"
    );

    Cinema::open(name, &section)
}

#[test]
fn at_the_top_new_titles_push_the_one_with_the_focus_down() {
    let mut cinema = slowly_changed("old-top-focus", "[...films(25, 50), ...films(60, 1, ' again')]");
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 1");

    look_at_title(tv);
    wait_for(tv, "Film 1 again");
    let_time_pass(tv);

    assert_eq!(tv.focused_name(), "Film 1 again");
    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn a_shorter_list_leaves_the_arrows_something_to_go_to() {
    let mut cinema = slowly_changed("old-shorter", "films(5, 50)");
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 1");
    tv.press_to(Key::ArrowDown, "Film 31");

    look_at_title(tv);
    wait_for(tv, "Film 246");
    let_time_pass(tv);
    tv.press(Key::ArrowDown);

    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn a_title_that_is_gone_leaves_the_focus_in_its_place() {
    let mut cinema = slowly_changed("old-gone", "films(60, 50)");
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    tv.press_to(Key::ArrowRight, "Film 1");
    tv.press_to(Key::ArrowDown, "Film 31");

    look_at_title(tv);
    wait_for(tv, "Film 2971");
    let_time_pass(tv);

    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn a_renewal_that_a_removal_met_is_not_shown() {
    let mut cinema = slowly_changed("old-removed", "[card(`Load ${loads}`)]");
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    leave_and_return(tv);
    let registry = Arc::clone(tv.app().services_mut().plugins.registry().unwrap());
    let plugin = PluginId::parse("com.example.cinema").unwrap();

    db_block_on(registry.remove(&plugin)).unwrap();
    let_time_pass(tv);

    assert_eq!(tv.app().screen(), Screen::Home);
    assert!(!is_shown(tv, "Load 2"));
    assert_eq!(tv.focus_problem(), None);
}

/// Any other option chosen while the old list is loaded again.
#[test]
fn a_filter_changed_during_a_renewal_wins() {
    let section = "films: {
      title: 'Films',
      filters: [{ id: 'genre', title: 'Genre', options: options('All', 'News') }],
      load: async ({ filter }) => {
        loads += 1;
        if (loads > 1) await pause(filter.genre === 'all' ? 400 : 10);
        return { items: films(60, 1, ` of ${filter.genre} ${loads}`), maxAge: 0 };
      },
    },";
    let mut cinema = Cinema::open("old-filter", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1 of all 1");
    leave_and_return(tv);
    tv.press_to(Key::ArrowRight, "Film 1 of all 1");

    change_filter(tv, "All", "News");
    wait_for(tv, "Film 1 of news 3");
    let_time_pass(tv);

    assert!(is_shown(tv, "Film 1 of news 3"));
    assert_eq!(tv.focus_problem(), None);
}
