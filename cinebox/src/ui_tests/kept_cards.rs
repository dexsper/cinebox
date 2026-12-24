//! What the user does with cards of plugins, from one run of the app to the next.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cinebox_core::{LibraryMark, ListStatus};
use cinebox_plugins::Registry;

use super::dpad::Tv;
use super::dpad::plugins::PATIENCE;
use super::plugins::Folder;
use super::sources::{self, wait_until};
use super::support::open_plugins;
use crate::screens::play::WatchCard;
use crate::services::plugins::{Access, Plugins};
use crate::services::{Services, db_block_on};
use crate::title::{plugin_card, plugin_title};

/// The app with the plugins of one folder.
struct Run {
    tv: Tv,
}

impl Run {
    /// Starts the app. The plugins stay closed.
    fn start(folder: &Folder) -> Self {
        let mut services = sources::services();
        services.plugins = Plugins::new(Some(folder.0.clone()));

        Self { tv: Tv::new(services) }
    }

    /// Starts the app and waits until its plugins are open.
    fn open(folder: &Folder) -> Self {
        let mut run = Self::start(folder);
        run.open_plugins();

        run
    }

    fn try_to_open_plugins(&mut self) {
        let services = self.services();
        services.plugins.open(&services.settings);
    }

    fn open_plugins(&mut self) {
        open_plugins(&mut self.tv);
    }

    fn services(&mut self) -> &mut Services {
        self.tv.app().services_mut()
    }

    fn wait(&mut self, what: &str, is_done: impl Fn(&mut Services) -> bool) {
        wait_until(&mut self.tv, what, |tv| is_done(tv.app().services_mut()));
    }

    fn wait_for_mark(&mut self, item: &str, mark: LibraryMark) {
        let card = plugin_card(item);

        self.wait("the mark", |services| services.library_mark(&card) == mark);
    }

    fn registry(&mut self) -> Arc<Registry> {
        Arc::clone(self.services().plugins.registry().unwrap())
    }

    fn end(mut self) {
        self.services().close();
    }
}

fn card(item: &str) -> WatchCard {
    WatchCard::Plugin(Box::new(plugin_card(item)))
}

fn database(folder: &Folder) -> PathBuf {
    folder.0.join("plugins.sqlite")
}

const fn planned(liked: bool) -> LibraryMark {
    LibraryMark { status: Some(ListStatus::Planned), liked }
}

#[test]
fn a_mark_and_a_watched_card_are_there_after_a_restart() {
    let folder = Folder::new("kept-restart");
    let mut run = Run::open(&folder);
    run.services().set_list_status(&card("ch-101"), Some(ListStatus::Planned));
    run.services().set_liked(&card("ch-101"), true);
    let registry = run.registry();
    let watched = plugin_card("ch-102");
    db_block_on(registry.note_watched(&watched.plugin, &watched.to_card())).unwrap();
    drop(registry);
    run.end();

    let mut next_run = Run::open(&folder);
    next_run.wait_for_mark("ch-101", planned(true));

    assert!(next_run.services().is_watched(&plugin_title("ch-102")));
    assert!(!next_run.services().is_watched(&plugin_title("ch-101")));
}

#[test]
fn the_last_of_many_quick_changes_is_there_after_a_restart() {
    let folder = Folder::new("kept-quick");
    let mut run = Run::open(&folder);
    let registry = run.registry();
    run.services().set_liked(&card("ch-100"), true);
    run.wait("a mark on the disk", |_| !db_block_on(registry.listed_cards()).unwrap().is_empty());
    drop(registry);
    for _ in 0..10 {
        run.services().set_list_status(&card("ch-101"), Some(ListStatus::Dropped));
        run.services().set_liked(&card("ch-101"), true);
        run.services().set_list_status(&card("ch-101"), None);
        run.services().set_liked(&card("ch-101"), false);
        run.services().set_list_status(&card("ch-101"), Some(ListStatus::Planned));
    }
    run.services().set_liked(&card("ch-102"), true);
    run.services().set_liked(&card("ch-102"), false);
    run.end();

    let mut next_run = Run::open(&folder);
    next_run.wait_for_mark("ch-101", planned(false));

    assert_eq!(next_run.services().library_mark(&plugin_title("ch-102")), LibraryMark::default());
}

#[test]
fn a_change_before_the_marks_are_read_adds_to_them() {
    let folder = Folder::new("kept-early");
    let mut run = Run::open(&folder);
    run.services().set_list_status(&card("ch-101"), Some(ListStatus::Planned));
    run.end();

    let mut next_run = Run::start(&folder);
    next_run.services().set_liked(&card("ch-101"), true);
    next_run.services().mark_watching_if_unset(&card("ch-101"));
    next_run.open_plugins();
    next_run.wait_for_mark("ch-101", planned(true));
    next_run.end();

    let mut last_run = Run::open(&folder);
    last_run.wait_for_mark("ch-101", planned(true));
}

#[test]
fn a_lost_database_is_made_anew() {
    let folder = Folder::new("kept-lost");
    let mut run = Run::open(&folder);
    run.services().set_list_status(&card("ch-101"), Some(ListStatus::Planned));
    run.end();
    // A run that has just ended may still have the file open.
    let started_at = Instant::now();
    while fs::remove_file(database(&folder)).is_err() {
        assert!(started_at.elapsed() < PATIENCE, "waited too long for the end of the run");
        std::thread::sleep(Duration::from_millis(10));
    }

    let mut next_run = Run::open(&folder);
    next_run.services().set_list_status(&card("ch-102"), Some(ListStatus::Planned));
    next_run.end();

    let mut last_run = Run::open(&folder);
    last_run.wait_for_mark("ch-102", planned(false));
    assert_eq!(last_run.services().library_mark(&plugin_title("ch-101")), LibraryMark::default());
}

#[test]
fn a_broken_database_stays_as_it_is_and_marks_last_until_the_end() {
    let folder = Folder::new("kept-broken");
    let contents = "this is not a database, but it may be all that is left of one";
    fs::write(database(&folder), contents).unwrap();
    let mut run = Run::start(&folder);
    run.try_to_open_plugins();
    run.wait("the failure", |services| matches!(services.plugins.access(), Access::Failed(_)));

    run.services().set_list_status(&card("ch-101"), Some(ListStatus::Planned));
    run.tv.settle();

    assert_eq!(run.services().library_mark(&plugin_title("ch-101")), planned(false));
    run.end();
    assert_eq!(fs::read_to_string(database(&folder)).unwrap(), contents);
}
