//! The filters of Discover: what goes away under the D-pad never takes the focus with it.

use cinebox_core::{MediaKind, Section};
use egui::Key;
use rust_i18n::t;

use super::Tv;
use super::plugins::{choose, wait_for};
use crate::app::nav::NavAction;
use crate::screens::discover::{Decade, DiscoverEntry, DiscoverFilters};
use crate::ui_tests::support::offline_services;

/// The app on the grid of series.
fn discover_tv(filters: DiscoverFilters) -> Tv {
    let mut tv = Tv::new(offline_services());
    tv.frame();

    let ctx = tv.harness.ctx.clone();
    let action = NavAction::OpenDiscover { section: Section::Tv, filters, entry: DiscoverEntry::Titles };
    tv.app().act(action, &ctx);
    wait_for(&mut tv, &t!("discover.all_genres"));

    tv
}

#[test]
fn a_removed_filter_hands_the_focus_on() {
    let filters = DiscoverFilters {
        decade: Some(Decade::Before1980),
        min_vote: Some(7),
        is_ended_only: true,
        ..DiscoverFilters::new(MediaKind::Tv)
    };
    let mut tv = discover_tv(filters);

    choose(&mut tv, "7+");
    assert_eq!(tv.focused_name(), t!("discover.ended_only"), "to the one after it");

    tv.press(Key::Enter);
    assert_eq!(tv.focused_name(), t!("discover.earlier"), "to the one before it when it was the last");

    tv.press(Key::Enter);
    assert_eq!(tv.focused_name(), t!("filter.filters"), "to the button of the drawer when none is left");
}
