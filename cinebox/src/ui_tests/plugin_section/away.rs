//! A section that was scrolled away from under the focus, or from under the open list of a filter.

use egui::{
    Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, TouchDeviceId, TouchId, TouchPhase, Vec2, pos2, vec2,
};

use super::super::dpad::plugins::stop_at;
use super::*;
use crate::platform::Profile;

const DESKTOP: Vec2 = vec2(1280.0, 800.0);

/// Turns of the wheel that go farther from the view than anything is built.
const FAR: usize = 12;

/// Turns of the wheel that go past the longest page here.
const TO_THE_END: usize = 60;

/// One turn of the wheel goes about as far as a screen.
const DOWN: Vec2 = vec2(0.0, -9_000.0);
const UP: Vec2 = vec2(0.0, 9_000.0);

/// Presses of an arrow that a remote repeats while it is held down.
const HELD: usize = 4;

const GRID: &str = "films: {
  title: 'Films',
  filters: [{ id: 'genre', title: 'Genre', options: options('All', 'News') }],
  load: () => ({ items: films(400) }),
},";

const SHELVES: &str = "films: {
  title: 'Films',
  filters: [{ id: 'genre', title: 'Genre', options: options('All', 'News') }],
  load: () => ({
    shelves: Array.from({ length: 40 }, (_, shelf) => ({ id: `${shelf}`, title: `Shelf ${shelf}`, items: films(5, shelf + 1) })),
  }),
},";

fn on(name: &str, sections: &str, profile: Profile, size: Vec2) -> Cinema {
    let services = Services::offline(Arc::new(db_block_on(Store::memory()).unwrap()));

    Cinema::start(name, sections, services, |services| Tv::on(services, profile, size))
}

fn focus_on(tv: &mut Tv, stop: Option<Id>) {
    tv.harness.ctx.memory_mut(|memory| memory.request_focus(stop.expect("the stop is there")));
    tv.settle();
}

/// The wheel of a mouse, or the pointer of an air remote, over the page.
fn scroll(tv: &mut Tv, delta: Vec2, turns: usize) {
    let (unit, phase, modifiers) = (MouseWheelUnit::Point, TouchPhase::Move, Modifiers::NONE);

    for _ in 0..turns {
        tv.harness.input_mut().events.push(Event::MouseWheel { unit, delta, phase, modifiers });
        tv.settle();
        tv.settle();
    }

    let_time_pass(tv);
}

fn point_at_page(tv: &mut Tv) {
    let center = tv.harness.ctx.content_rect().center();
    tv.harness.input_mut().events.push(Event::PointerMoved(center));
    tv.settle();
}

/// A finger that moves slowly and stops before it is lifted.
fn drag(tv: &mut Tv, from: Pos2, way: Vec2) {
    const STEPS: u8 = 10;

    touch(tv, TouchPhase::Start, from);
    for step in 1..=STEPS {
        touch(tv, TouchPhase::Move, from + way * (f32::from(step) / f32::from(STEPS)));
    }

    touch(tv, TouchPhase::Move, from + way);
    touch(tv, TouchPhase::End, from + way);
    let_time_pass(tv);
}

/// One frame of a touch, with the pointer that it stands for.
fn touch(tv: &mut Tv, phase: TouchPhase, pos: Pos2) {
    let events = &mut tv.harness.input_mut().events;
    events.push(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(1), phase, pos, force: None });
    events.push(Event::PointerMoved(pos));

    if phase != TouchPhase::Move {
        let pressed = phase == TouchPhase::Start;
        events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
    }

    tv.frame();
}

/// The arrow is down for some frames, too fast for the page to follow.
fn hold(tv: &mut Tv, key: Key) {
    let event = |pressed, repeat| {
        let modifiers = Modifiers::NONE;
        Event::Key { key, physical_key: None, pressed, repeat, modifiers }
    };

    for turn in 0..=HELD {
        tv.harness.input_mut().events.push(event(true, turn > 0));
        tv.frame();
    }

    tv.harness.input_mut().events.push(event(false, false));
    let_time_pass(tv);
}

fn tab_backwards(tv: &mut Tv) {
    let modifiers = Modifiers::SHIFT;
    let key = Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers };
    tv.harness.input_mut().events.push(key);
    tv.settle();
}

/// Opens the list of the filter in which `option` is chosen.
fn open_list(tv: &mut Tv, option: &str) {
    tv.harness.query_by_value(option).unwrap().click();
    tv.settle();
}

#[test]
fn a_held_arrow_goes_the_same_way_after_the_page_was_scrolled_away() {
    for (name, section) in [("away-grid", GRID), ("away-shelves", SHELVES)] {
        let mut cinema = Cinema::open(name, section);
        let tv = &mut cinema.tv;
        wait_for(tv, "Film 1");
        let filter = filter_with(tv, "All");
        point_at_page(tv);
        focus_on(tv, filter);
        hold(tv, Key::ArrowDown);
        let expected = tv.focused_name();
        focus_on(tv, filter);

        scroll(tv, DOWN, FAR);
        let is_filter_in_view = tv.focus_problem().is_none();
        hold(tv, Key::ArrowDown);

        assert!(!is_filter_in_view, "{name}");
        assert_eq!(tv.focused_name(), expected, "{name}");
        assert_eq!(tv.focus_problem(), None, "{name}");
    }
}

#[test]
fn up_leads_back_to_the_filter_after_the_page_was_scrolled_away() {
    for (name, section) in [("away-back-grid", GRID), ("away-back-shelves", SHELVES)] {
        let mut cinema = Cinema::open(name, section);
        let tv = &mut cinema.tv;
        wait_for(tv, "Film 1");
        let filter = filter_with(tv, "All");
        point_at_page(tv);
        focus_on(tv, filter);
        scroll(tv, DOWN, FAR);

        tv.press(Key::ArrowDown);
        let below = tv.focused_name();
        tv.press(Key::ArrowUp);

        assert_eq!(below, "Film 1", "{name}");
        assert_eq!(tv.focused(), filter, "{name}");
    }
}

#[test]
fn up_from_below_a_grid_that_was_scrolled_away_goes_to_its_last_row() {
    let section = "films: { title: 'Films', load: ({ page }) => {
      if (page > 1) throw new Error('no such server');
      return { items: films(400), hasMore: true };
    } },";
    let mut cinema = Cinema::open("away-below", section);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    point_at_page(tv);
    scroll(tv, DOWN, TO_THE_END);
    wait_for(tv, &t!("common.retry"));
    let retry = stop_at(tv, &t!("common.retry"));
    focus_on(tv, retry);
    hold(tv, Key::ArrowUp);
    let expected = tv.focused_name();
    focus_on(tv, retry);

    scroll(tv, UP, TO_THE_END);
    let is_retry_in_view = tv.focus_problem().is_none();
    hold(tv, Key::ArrowUp);

    assert!(!is_retry_in_view);
    assert_eq!(tv.focused_name(), expected);
}

#[test]
fn tab_backwards_past_the_first_control_goes_to_the_last_tile() {
    let mut cinema = on("away-tab", GRID, Profile::desktop(), DESKTOP);
    let tv = &mut cinema.tv;
    tap(tv, "Films");
    wait_for(tv, "Film 1");
    // The desktop has no stops before the first arrow.
    tv.press(Key::ArrowDown);
    let first = focus::placed(&tv.harness.ctx).first().map(|stop| stop.id);
    focus_on(tv, first);

    // The edges of the window are controls too.
    sources::wait_until(tv, "a tile", |tv| {
        tab_backwards(tv);
        tv.focused_name().starts_with("Film ")
    });

    assert_eq!(tv.focused_name(), "Film 400");
}

#[test]
fn the_list_of_a_filter_closes_once_a_finger_has_moved_it_out_of_view() {
    for (name, size) in [("away-upright", PHONE.size), ("away-side", PHONE_ON_ITS_SIDE.size)] {
        let mut cinema = on(name, GRID, Profile::handheld(), size);
        let tv = &mut cinema.tv;
        tap(tv, &t!("rail.sections"));
        tap(tv, "Films");
        wait_for(tv, "Film 1");
        open_list(tv, "All");
        assert!(is_shown(tv, "News"), "{name}");

        // Beside the list.
        let below = pos2(size.x - 40.0, size.y - 100.0);
        drag(tv, below, vec2(0.0, -30.0));
        let is_open_in_view = is_shown(tv, "News");
        drag(tv, below, vec2(0.0, -200.0));

        assert!(is_open_in_view, "{name}");
        assert!(!is_shown(tv, "News"), "{name}");
    }
}

#[test]
fn the_list_of_a_filter_closes_when_the_row_of_filters_moves_on() {
    let section = "films: {
      title: 'Films',
      filters: ['One', 'Two', 'Three', 'Four'].map((name) => ({ id: name, title: name, options: options(`${name} all`, `${name} news`) })),
      load: () => ({ items: films(3) }),
    },";
    let mut cinema = on("away-sideways", section, Profile::handheld(), PHONE.size);
    let tv = &mut cinema.tv;
    tap(tv, &t!("rail.sections"));
    tap(tv, "Films");
    wait_for(tv, "Film 1");
    open_list(tv, "One all");
    let row = tv.harness.query_by_value("One all").unwrap().rect().center().y;
    assert!(is_shown(tv, "One news"));

    drag(tv, pos2(PHONE.size.x - 40.0, row), vec2(-300.0, 0.0));

    assert!(!is_shown(tv, "One news"));
}

#[test]
fn the_list_of_a_filter_closes_when_the_wheel_moves_its_page_away() {
    let mut cinema = on("away-wheel", GRID, Profile::desktop(), DESKTOP);
    let tv = &mut cinema.tv;
    tap(tv, "Films");
    wait_for(tv, "Film 1");
    // The menu lies over the filters for as long as the mouse is on it.
    point_at_page(tv);
    open_list(tv, "All");
    assert!(is_shown(tv, "News"));

    point_at_page(tv);
    scroll(tv, DOWN, FAR);
    let is_open = is_shown(tv, "News");
    tv.press(Key::ArrowDown);

    assert!(!is_open);
    assert_eq!(tv.focus_problem(), None, "the arrows go on where the page is now");
}

#[test]
fn a_remote_keeps_to_an_open_list_and_its_page_stays() {
    let mut cinema = Cinema::open("away-remote", GRID);
    let tv = &mut cinema.tv;
    wait_for(tv, "Film 1");
    let filter = filter_with(tv, "All");
    focus_on(tv, filter);
    let place = tile_rect(tv, "Film 1");
    tv.press(Key::Enter);

    hold(tv, Key::ArrowDown);
    let at_the_end = tv.focused_name();
    point_at_page(tv);
    scroll(tv, DOWN, FAR);

    assert_eq!(at_the_end, "News");
    assert!(is_shown(tv, "News"));
    assert_eq!(tile_rect(tv, "Film 1"), place);
}
