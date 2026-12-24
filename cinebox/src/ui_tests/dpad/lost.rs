//! What becomes of the screens of a plugin on a TV when the user removes it, turns it off or updates it.

use std::sync::Arc;
use std::time::Duration;

use cinebox_core::ListStatus;
use egui::vec2;
use rust_i18n::t;

use super::Tv;
use super::cards::{Cards, code, is_page, is_player, news, plugin_id};
use super::paths::{ONE_SOURCE, TWO_SOURCES, air_card, extensions, own_card, set_status};
use super::plugins::{choose, place_of, stop_at, tap, wait_for};
use crate::app::nav::{NavAction, Screen};
use crate::platform::Profile;
use crate::services::plugins::Change;
use crate::ui_tests::sources::{install_plugin, is_painted, services, wait_until};

/// Longer than [`SLOW_SECTION`] takes to load.
const A_WHILE: Duration = Duration::from_millis(700);

const SLOW_SECTION: &str = "sections: { films: { title: 'Films', load: async () => {
  await new Promise((done) => setTimeout(done, 400));

  return { items: [{ id: 'late', title: 'Late film' }] };
} } },";

/// Everything that takes a plugin away from the user.
fn losses() -> [(&'static str, Change); 2] {
    [("off", Change::TurnOff(plugin_id())), ("removed", Change::Remove(plugin_id()))]
}

/// `name` has to differ from the names in the other tests.
fn cards(name: &str, extensions: &str) -> Cards {
    Cards::on(Profile::tv(), super::SCREEN, &format!("lost-{name}"), extensions, services())
}

fn act(cards: &mut Cards, action: NavAction) {
    let ctx = cards.tv.harness.ctx.clone();
    cards.tv.app().act(action, &ctx);
    cards.tv.settle_fully();
}

/// Makes the changes in the settings, opened over whatever is on the screen, and closes them.
fn change_in_settings(cards: &mut Cards, changes: impl IntoIterator<Item = Change>) {
    act(cards, NavAction::OpenSettings);
    let before = cards.tv.app().screen();

    for change in changes {
        cards.change(change);
        assert_eq!(cards.tv.app().screen(), before, "nothing leaves from behind the settings");
    }

    cards.tv.back();
    cards.tv.settle_fully();
}

/// Installs another version of the plugin by hand.
fn update(cards: &mut Cards, extensions: &str) {
    let newer = code(extensions).replace("1.0.0", "1.1.0");
    install_plugin(&mut cards.tv, &newer);
    cards.tv.settle();
}

fn open_section(cards: &mut Cards) {
    choose(&mut cards.tv, "Films");
    wait_for(&mut cards.tv, "Film 1");
}

/// The page of the news, opened from the section.
fn open_news(cards: &mut Cards) {
    choose(&mut cards.tv, "Evening news");
    wait_for(&mut cards.tv, &t!("media.watch"));
}

/// The releases of the news, from the only source.
fn open_releases(cards: &mut Cards) {
    choose(&mut cards.tv, &t!("media.watch"));
    wait_for(&mut cards.tv, "Dubbed");
}

fn is_section(screen: Screen) -> bool {
    matches!(screen, Screen::PluginSection { .. })
}

#[test]
fn a_section_leaves_for_home_with_the_remote_on_the_menu() {
    for (name, loss) in losses() {
        let mut cards = cards(&format!("section-{name}"), &extensions(ONE_SOURCE));
        open_section(&mut cards);

        change_in_settings(&mut cards, [loss]);

        let tv = &mut cards.tv;
        assert_eq!(tv.app().screen(), Screen::Home, "{name}");
        assert_eq!(tv.focused(), stop_at(tv, &t!("rail.home")), "{name}");
        assert_eq!(tv.focus_problem(), None, "{name}");
    }
}

#[test]
fn a_section_leaves_for_home_without_a_remote_too() {
    let devices = [
        ("desktop", Profile::desktop(), vec2(1280.0, 800.0)),
        ("upright", Profile::handheld(), vec2(390.0, 844.0)),
        ("side", Profile::handheld(), vec2(844.0, 390.0)),
    ];

    for (device, profile, size) in devices {
        for (name, loss) in losses() {
            let folder = format!("lost-section-{name}-{device}");
            let mut cards = Cards::on(profile, size, &folder, &extensions(ONE_SOURCE), services());
            let tv = &mut cards.tv;
            if place_of(tv, &t!("rail.sections")).is_some() {
                tap(tv, &t!("rail.sections"));
            }

            tap(tv, "Films");
            wait_for(tv, "Film 1");

            cards.change(loss);
            cards.tv.settle_fully();

            assert_eq!(cards.tv.app().screen(), Screen::Home, "{name} on {device}");
            assert_eq!(place_of(&cards.tv, "Film 1"), None, "{name} on {device}");
        }
    }
}

#[test]
fn screens_deep_in_the_stack_are_not_on_the_way_back() {
    for (name, loss) in losses() {
        let mut cards = cards(&format!("deep-{name}"), &extensions(ONE_SOURCE));
        open_section(&mut cards);
        open_news(&mut cards);
        open_releases(&mut cards);
        act(&mut cards, NavAction::OpenSearch { query: String::from("Dune") });

        change_in_settings(&mut cards, [loss]);

        let tv = &mut cards.tv;
        assert_eq!(tv.app().screen(), Screen::Search, "{name}");
        tv.back();
        assert!(is_page(tv.app().screen()), "{name}: the releases are gone too");
        tv.back();
        tv.settle_fully();
        assert_eq!(tv.app().screen(), Screen::Home, "{name}");
        assert_eq!(tv.focused(), stop_at(tv, &t!("rail.home")), "{name}");
        assert!(!tv.is_closed, "{name}");
    }
}

#[test]
fn the_releases_of_a_card_leave_for_its_page() {
    for (name, loss) in losses() {
        let mut cards = cards(&format!("source-{name}"), &extensions(ONE_SOURCE));
        open_section(&mut cards);
        open_news(&mut cards);
        open_releases(&mut cards);
        choose(&mut cards.tv, "Dubbed");
        wait_for(&mut cards.tv, "Part one");

        change_in_settings(&mut cards, [loss]);

        let tv = &mut cards.tv;
        assert!(is_page(tv.app().screen()), "{name}");
        assert_eq!(place_of(tv, "Part one"), None, "{name}");
        tv.back();
        assert_eq!(tv.app().screen(), Screen::Home, "{name}");
    }
}

#[test]
fn back_reaches_the_menu_after_the_releases_were_lost() {
    let mut cards = cards("menu", &extensions(ONE_SOURCE));
    wait_for(&mut cards.tv, "Dune");
    let tile = stop_at(&cards.tv, "Dune").unwrap();
    cards.tv.focus_on(tile);
    act(&mut cards, NavAction::OpenCard { plugin: plugin_id(), card: Box::new(news()) });
    open_releases(&mut cards);
    change_in_settings(&mut cards, [Change::TurnOff(plugin_id())]);
    let tv = &mut cards.tv;

    tv.back();
    tv.settle_fully();
    let on_home = tv.focused();
    tv.back();

    assert_eq!(on_home, Some(tile));
    assert_eq!(tv.focused(), stop_at(tv, &t!("rail.home")));
    assert!(!tv.is_closed);
}

#[test]
fn the_question_where_to_watch_closes() {
    for (name, loss) in losses() {
        let mut cards = cards(&format!("popup-{name}"), &extensions(TWO_SOURCES));
        open_section(&mut cards);
        open_news(&mut cards);
        choose(&mut cards.tv, &t!("media.watch"));
        wait_for(&mut cards.tv, &t!("sources.title"));

        cards.change(loss);
        cards.tv.settle_fully();

        let tv = &mut cards.tv;
        assert_eq!(place_of(tv, &t!("sources.title")), None, "{name}");
        assert!(is_page(tv.app().screen()), "{name}");
        tv.back();
        assert_eq!(tv.app().screen(), Screen::Home, "{name}");
    }
}

#[test]
fn a_section_that_is_loading_leaves_and_loads_anew_when_it_is_back() {
    let mut cards = cards("loading", SLOW_SECTION);
    choose(&mut cards.tv, "Films");

    cards.change(Change::TurnOff(plugin_id()));
    std::thread::sleep(A_WHILE);
    cards.tv.settle();
    let after_loss = cards.tv.app().screen();
    cards.change(Change::TurnOn(plugin_id()));
    choose(&mut cards.tv, "Films");

    assert_eq!(after_loss, Screen::Home);
    assert_eq!(place_of(&cards.tv, "Late film"), None, "what was on its way is not kept");
    wait_for(&mut cards.tv, "Late film");
}

#[test]
fn a_plugin_started_anew_in_the_settings_keeps_its_section() {
    let mut cards = cards("restart", &extensions(ONE_SOURCE));
    open_section(&mut cards);

    change_in_settings(&mut cards, [Change::TurnOff(plugin_id()), Change::TurnOn(plugin_id())]);

    assert!(is_section(cards.tv.app().screen()));
    assert!(place_of(&cards.tv, "Film 1").is_some());
}

#[test]
fn a_video_from_a_section_plays_on_and_back_leads_past_the_section() {
    for (name, loss) in losses() {
        let mut cards = cards(&format!("playing-{name}"), &extensions(ONE_SOURCE));
        open_section(&mut cards);
        choose(&mut cards.tv, "On air");
        cards.wait_for_player();

        cards.change(loss);
        let while_playing = cards.tv.app().screen();
        cards.tv.back();
        cards.tv.settle_fully();

        assert!(is_player(while_playing), "{name}: {while_playing:?}");
        assert_eq!(cards.tv.app().screen(), Screen::Home, "{name}");
        assert_eq!(cards.tv.focused(), stop_at(&cards.tv, &t!("rail.home")), "{name}");
    }
}

#[test]
fn a_video_from_the_releases_leads_back_to_the_page_of_the_card() {
    let mut cards = cards("playing-source", &extensions(ONE_SOURCE));
    open_section(&mut cards);
    open_news(&mut cards);
    open_releases(&mut cards);
    choose(&mut cards.tv, "Dubbed");
    choose(&mut cards.tv, "Part one");
    cards.wait_for_player();

    cards.change(Change::Remove(plugin_id()));
    cards.tv.back();

    assert!(is_page(cards.tv.app().screen()));
    wait_for(&mut cards.tv, &t!("card.not_installed"));
}

#[test]
fn releases_that_others_have_replaced_are_not_on_the_way_back() {
    let mut cards = cards("replaced", &extensions(ONE_SOURCE));
    act(&mut cards, NavAction::OpenCard { plugin: plugin_id(), card: Box::new(news()) });
    open_releases(&mut cards);
    let other = own_card("other", "Other news");
    act(&mut cards, NavAction::OpenCard { plugin: plugin_id(), card: Box::new(other) });
    choose(&mut cards.tv, &t!("media.watch"));
    wait_for(&mut cards.tv, &t!("sources.no_title"));
    let tv = &mut cards.tv;

    tv.back();
    wait_for(tv, "Other news");
    tv.back();

    assert!(is_page(tv.app().screen()));
    wait_for(tv, "Evening news");
    assert_eq!(tv.focused(), stop_at(tv, &t!("media.watch")));
}

#[test]
fn an_old_card_plays_also_with_new_code() {
    let mut cards = cards("old-card", &extensions(ONE_SOURCE));
    set_status(&mut cards, air_card(), Some(ListStatus::Watching));

    update(&mut cards, &extensions(ONE_SOURCE).replace("${file.id}", "new-${file.id}"));
    choose(&mut cards.tv, &t!("rail.library"));
    choose(&mut cards.tv, "On air");
    cards.wait_for_player();

    assert!(is_player(cards.tv.app().screen()));
    assert_eq!(cards.player.links(), ["https://cdn.example.com/new-air.mp4"]);
}

#[test]
fn a_new_card_plays_with_new_code() {
    let mut cards = cards("new-card", &extensions(ONE_SOURCE));

    update(&mut cards, &extensions(ONE_SOURCE));
    open_section(&mut cards);
    choose(&mut cards.tv, "On air");
    cards.wait_for_player();

    assert_eq!(cards.player.links(), ["https://cdn.example.com/air.mp4"]);
}

#[test]
fn an_old_card_does_not_play_with_the_same_code_installed_again() {
    let mut cards = cards("old-card-again", &extensions(ONE_SOURCE));
    set_status(&mut cards, air_card(), Some(ListStatus::Watching));

    cards.change(Change::Remove(plugin_id()));
    install_plugin(&mut cards.tv, &code(&extensions(ONE_SOURCE)));
    choose(&mut cards.tv, &t!("rail.library"));
    choose(&mut cards.tv, "On air");

    assert!(is_page(cards.tv.app().screen()));
}

#[test]
fn releases_are_those_of_the_new_code_after_an_update() {
    let mut cards = cards("update-source", &extensions(ONE_SOURCE));
    open_section(&mut cards);
    open_news(&mut cards);
    open_releases(&mut cards);

    act(&mut cards, NavAction::OpenSettings);
    update(&mut cards, &extensions(ONE_SOURCE).replace("Dubbed", "Remastered").replace("Example HD", "Better HD"));
    cards.tv.back();
    wait_for(&mut cards.tv, "Remastered");

    let tv = &cards.tv;
    assert_eq!(place_of(tv, "Dubbed"), None);
    assert!(place_of(tv, "Better HD").is_some(), "the source has its new name");
}

#[test]
fn the_question_where_to_watch_is_asked_again_after_an_update() {
    let mut cards = cards("update-popup", &extensions(TWO_SOURCES));
    open_section(&mut cards);
    open_news(&mut cards);
    choose(&mut cards.tv, &t!("media.watch"));
    wait_until(&mut cards.tv, "the source to be found", |tv| is_painted(tv, &t!("sources.found")));

    // Now none of them has the title, and the first one is gone.
    let one_source = extensions(ONE_SOURCE).replace("title.id === 'news' &&", "false &&");
    update(&mut cards, &one_source);

    wait_until(&mut cards.tv, "the new answer", |tv| !is_painted(tv, &t!("sources.found")));
    wait_until(&mut cards.tv, "the new answer", |tv| is_painted(tv, &t!("sources.not_found")));
    assert!(place_of(&cards.tv, "Example HD").is_some());
    assert_eq!(place_of(&cards.tv, "Example SD"), None);
}

#[test]
fn a_card_plays_again_with_the_code_it_came_from() {
    let mut cards = cards("same-code", &extensions(ONE_SOURCE));
    set_status(&mut cards, air_card(), Some(ListStatus::Watching));
    let player = Arc::clone(&cards.player);
    choose(&mut cards.tv, &t!("rail.library"));

    change_in_settings(&mut cards, [Change::TurnOff(plugin_id()), Change::TurnOn(plugin_id())]);
    choose(&mut cards.tv, "On air");

    wait_until(&mut cards.tv, "the player", |_: &mut Tv| !player.links().is_empty());
}
