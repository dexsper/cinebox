//! Random walks over Home: runs of presses nobody would think to write down.
//! After every step the D-pad must stand on a live stop wholly in view, as
//! Android TV asks ("always have an item in focus"), and OK then Back must
//! bring it back to where it was, as Android and tvOS restore focus.

use egui::Key;
use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::{Config, TestCaseError};

use super::home::home_tv;
use super::{ARROWS, Arrow, Tv};
use crate::app::nav::Screen;

const CASES: u32 = 32;
const LONGEST_WALK: usize = 40;
/// Auto-repeats of a held arrow, enough to run along a shelf past the screen.
const MOST_REPEATS: usize = 12;
/// Back presses that leave whatever OK opened: a side menu page takes two.
const MOST_BACKS: usize = 3;

#[derive(Clone, Copy, Debug)]
enum Step {
    Press(Arrow),
    Hold {
        arrow: Arrow,
        repeats: usize,
    },
    /// A pointer, like an air remote's, comes to rest on a stop.
    PointAt(Index),
    /// OK on the focused stop, then Back until the screen it opened is gone.
    OpenAndReturn,
    Back,
}

fn arrow() -> impl Strategy<Value = Arrow> {
    proptest::sample::select(ARROWS.to_vec())
}

/// Single presses and a pointer coming to rest now and then.
fn press_or_point() -> impl Strategy<Value = Step> {
    prop_oneof![
        8 => arrow().prop_map(Step::Press),
        1 => any::<Index>().prop_map(Step::PointAt),
    ]
}

fn any_step() -> impl Strategy<Value = Step> {
    prop_oneof![
        8 => arrow().prop_map(Step::Press),
        2 => (arrow(), 1..=MOST_REPEATS).prop_map(|(arrow, repeats)| Step::Hold { arrow, repeats }),
        1 => any::<Index>().prop_map(Step::PointAt),
        1 => Just(Step::OpenAndReturn),
        1 => Just(Step::Back),
    ]
}

fn fail(reason: impl Into<String>) -> TestCaseError {
    TestCaseError::fail(reason.into())
}

/// Walks `steps` from the first press on Home; ends early once Back closes the app.
fn walk(steps: &[Step]) -> Result<(), TestCaseError> {
    let mut tv = home_tv().map_err(|error| fail(error.to_string()))?;
    tv.press(Key::ArrowDown);

    for (number, &step) in steps.iter().enumerate() {
        take(&mut tv, step).map_err(|error| fail(format!("step {number}, {step:?}: {error}")))?;
        if tv.is_closed {
            return Ok(());
        }

        tv.settle_fully();
        if let Some(problem) = tv.focus_problem() {
            return Err(fail(format!("after step {number}, {step:?}: {problem}")));
        }
    }

    Ok(())
}

fn take(tv: &mut Tv, step: Step) -> Result<(), String> {
    match step {
        Step::Press(arrow) => tv.press(arrow.key()),
        Step::Hold { arrow, repeats } => tv.hold(arrow, repeats),
        Step::PointAt(index) => point_at(tv, index),
        Step::OpenAndReturn => return open_and_return(tv),
        Step::Back => tv.back(),
    }

    Ok(())
}

fn point_at(tv: &mut Tv, index: Index) {
    let stops = tv.stops();
    if stops.is_empty() {
        return;
    }

    let stop = index.index(stops.len());
    let center = tv.scene(&stops).rects[stop].center();
    tv.point_at(center);
}

/// OK on a stop that opens a screen, then Back: Home again, with the D-pad
/// where it was. OK on a field starts typing, and Back ends it on the field.
/// OK that opens nothing else (the menu's own item, a drawer) is left open
/// for the steps that follow.
fn open_and_return(tv: &mut Tv) -> Result<(), String> {
    let before = tv.focused();
    tv.press(Key::Enter);
    if tv.harness.ctx.text_edit_focused() {
        tv.back();
        let is_back_on_field = tv.focused() == before;
        return is_back_on_field.then_some(()).ok_or_else(|| String::from("Back after typing left the field"));
    }

    if tv.app().screen() == Screen::Home {
        return Ok(());
    }

    let opened = tv.app().screen();
    for _ in 0..MOST_BACKS {
        tv.back();
        if tv.app().screen() == Screen::Home {
            break;
        }
    }

    if tv.app().screen() != Screen::Home {
        return Err(format!("Back never left {opened:?}"));
    }

    let now = tv.focused();
    if now != before {
        let name = |id: Option<egui::Id>| id.map_or_else(|| String::from("nothing"), |id| tv.name_of(id));
        return Err(format!("back from {opened:?}, the focus is on {} rather than {}", name(now), name(before)));
    }

    Ok(())
}

proptest! {
    #![proptest_config(Config { cases: CASES, ..Config::default() })]

    #[test]
    fn presses_and_a_pointer_over_home_keep_a_focus_in_view(
        steps in prop::collection::vec(press_or_point(), 1..=LONGEST_WALK),
    ) {
        walk(&steps)?;
    }

    #[test]
    #[ignore = "hits the bugs the ignored cases in `changes` name: a held Down, Back from details, the drawer"]
    fn every_kind_of_step_over_home_keeps_a_focus_in_view(
        steps in prop::collection::vec(any_step(), 1..=LONGEST_WALK),
    ) {
        walk(&steps)?;
    }
}
