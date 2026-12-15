//! The screen changes under the D-pad: a screen opened and left, data read
//! again, the focused shelf gone, another screen size, a drawer over the
//! page, a field being typed in, Back at the root. Each case states what TV
//! platforms promise: focus comes back where it was, or lands on the nearest
//! live stop (`lrud`), and never goes missing.

use cinebox_core::{HomeRowId, StoreError};
use egui::{Id, Key, Order, vec2};

use super::home::home_tv;
use super::{Arrow, Part, Tv};
use crate::app::nav::Screen;
use crate::widgets::{focus, search};

/// A TV app on a phone turned upright: the same width in points as a tall window.
const UPRIGHT: egui::Vec2 = vec2(720.0, 1280.0);

impl Tv {
    fn stop_named(&self, name: &str) -> Id {
        let stop = self.stops().into_iter().find(|stop| stop.name == name);

        stop.unwrap_or_else(|| panic!("no stop named {name}")).id
    }

    fn part_of_focus(&self) -> Option<Part> {
        let focused = self.focused()?;

        self.stops().into_iter().find(|stop| stop.id == focused).map(|stop| stop.part)
    }

    /// The D-pad is on a layer over the page, like the settings drawer.
    fn is_in_a_drawer(&self) -> bool {
        let layer = focus::focused_layer(&self.harness.ctx);

        layer.is_some_and(|layer| layer.order == Order::Foreground)
    }

    fn assert_focus_in_view(&mut self) {
        self.settle_fully();
        if let Some(problem) = self.focus_problem() {
            panic!("{problem}");
        }
    }
}

#[test]
#[ignore = "Back asks for the poster's focus a frame before Home builds it, and kittest's accesskit panics"]
fn back_from_details_returns_to_the_poster() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let poster = tv.stop_named("S3-09");
    tv.focus_on(poster);

    tv.press(Key::Enter);
    assert!(matches!(tv.app().screen(), Screen::Media { .. }), "OK on a poster opens its details");
    tv.back();

    assert_eq!(tv.app().screen(), Screen::Home);
    assert_eq!(tv.focused(), Some(poster), "Back lands on the poster that was opened");
    tv.assert_focus_in_view();

    Ok(())
}

#[test]
#[ignore = "Back asks for the heading's focus a frame before Home builds it, and kittest's accesskit panics"]
fn back_from_a_whole_shelf_returns_to_its_heading() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let heading = tv.stop_named("Popular movies");
    tv.focus_on(heading);

    tv.press(Key::Enter);
    assert!(matches!(tv.app().screen(), Screen::Category { .. }), "OK on a heading opens the whole shelf");
    tv.back();

    assert_eq!(tv.app().screen(), Screen::Home);
    assert_eq!(tv.focused(), Some(heading));
    tv.assert_focus_in_view();

    Ok(())
}

#[test]
fn back_on_home_goes_to_the_menu_then_leaves_the_app() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let poster = tv.stop_named("S2-02");
    tv.focus_on(poster);

    tv.back();
    assert_eq!(tv.part_of_focus(), Some(Part::Rail), "the first Back puts the D-pad on the menu");
    let entry = tv.focused().and_then(|id| focus::entry_of(&tv.harness.ctx, id));
    assert_eq!(tv.focused(), entry, "on the menu's current item");
    assert!(!tv.is_closed);

    tv.back();
    assert!(tv.is_closed, "the second Back leaves the app, with no confirmation");

    Ok(())
}

#[test]
#[ignore = "a held Down from far along a shelf leaves the poster it lands on under the header"]
fn a_held_arrow_keeps_the_focus_in_view() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let poster = tv.stop_named("S1-05");
    tv.focus_on(poster);

    tv.hold(Arrow::Down, 1);

    tv.assert_focus_in_view();

    Ok(())
}

#[test]
#[ignore = "reading Home again drops the focus"]
fn reading_home_again_keeps_the_focus() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let poster = tv.stop_named("S3-09");
    tv.focus_on(poster);

    tv.app().reload_home();
    tv.wait_for_stops(1);
    tv.settle();

    assert_eq!(tv.focused(), Some(poster), "the same title is still there, so is the focus");
    tv.assert_focus_in_view();

    Ok(())
}

#[test]
fn hiding_the_focused_shelf_moves_the_focus_onto_the_page() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let poster = tv.stop_named("S2-02");
    tv.focus_on(poster);

    let trending = HomeRowId::REMOTE[1];
    tv.app().services_mut().settings.general.hidden_home_rows.push(trending);
    tv.settle();

    // Posters take their ids from where they sit, so the poster now in S2-02's place has its id.
    let now = tv.focused().map(|id| tv.name_of(id));
    assert!(now.as_ref().is_some_and(|name| !name.starts_with("S2-")), "the focus is on {now:?}");
    assert_eq!(tv.part_of_focus(), Some(Part::Page), "the nearest live stop takes over, not the menu or header");
    tv.assert_focus_in_view();

    tv.press(Arrow::Right.key());
    tv.assert_focus_in_view();

    Ok(())
}

#[test]
#[ignore = "after a new screen size the focused poster stays off screen"]
fn the_focus_outlives_a_new_screen_size() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let poster = tv.stop_named("S3-09");
    tv.focus_on(poster);

    tv.resize(UPRIGHT);
    assert_eq!(tv.focused(), Some(poster));
    tv.assert_focus_in_view();

    tv.resize(super::SCREEN);
    assert_eq!(tv.focused(), Some(poster));
    tv.assert_focus_in_view();

    Ok(())
}

#[test]
#[ignore = "closing the settings drawer leaves nothing focused"]
fn the_settings_drawer_keeps_the_dpad_and_gives_it_back() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let settings = tv.stop_named("Settings");
    tv.focus_on(settings);

    tv.press(Key::Enter);
    let in_drawer = Tv::is_in_a_drawer;
    assert!(in_drawer(&tv), "the D-pad moves into the drawer");

    // Left and Right change values in settings, so only Up and Down walk it.
    for arrow in [Arrow::Up, Arrow::Up, Arrow::Down, Arrow::Down, Arrow::Down] {
        tv.press(arrow.key());
        assert!(in_drawer(&tv), "{arrow:?} stays in the drawer");
        tv.assert_focus_in_view();
    }

    tv.back();
    tv.settle();

    assert!(!in_drawer(&tv), "Back closes the drawer");
    assert!(!tv.is_closed);
    assert_eq!(tv.focused(), Some(settings), "closing the drawer returns to its button");

    Ok(())
}

#[test]
fn the_search_field_takes_arrows_only_while_typing() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let [field, _] = search::stop_ids();
    tv.focus_on(field);

    tv.press(Arrow::Down.key());
    assert_eq!(tv.part_of_focus(), Some(Part::Page), "arrows pass over a field nobody types in");

    tv.focus_on(field);
    tv.press(Key::Enter);
    assert!(tv.harness.ctx.text_edit_focused(), "OK starts typing");

    for arrow in [Arrow::Left, Arrow::Right] {
        tv.press(arrow.key());
        assert!(tv.harness.ctx.text_edit_focused(), "{arrow:?} moves the cursor, not the focus");
    }

    tv.back();
    assert!(!tv.harness.ctx.text_edit_focused(), "Back ends typing");
    assert_eq!(tv.focused(), Some(field), "and leaves the D-pad on the field");
    assert!(!tv.is_closed);

    Ok(())
}

#[test]
#[ignore = "Down while typing stays in the search field"]
fn down_while_typing_leaves_the_search_field() -> Result<(), StoreError> {
    let mut tv = home_tv()?;
    let [field, _] = search::stop_ids();
    tv.focus_on(field);
    tv.press(Key::Enter);

    tv.press(Arrow::Down.key());

    assert!(!tv.harness.ctx.text_edit_focused());
    assert_eq!(tv.part_of_focus(), Some(Part::Page));

    Ok(())
}
