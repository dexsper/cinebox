use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use rust_i18n::t;

use crate::app::nav::NavAction;
use crate::theme::Theme;
use crate::widgets::chrome;
use crate::widgets::search::{self, SearchBar};

const HEADER_HARNESS: egui::Vec2 = vec2(800.0, 200.0);

struct HeaderState {
    header: chrome::Header,
    theme: Theme,
    action: Option<NavAction>,
    fonts: bool,
    search: SearchBar,
}

/// The side menu is there and has the settings.
fn header_harness(search: SearchBar) -> Harness<'static, HeaderState> {
    header_harness_with(chrome::Header { has_settings: false, is_settings_open: false }, search)
}

fn header_harness_with(header: chrome::Header, search: SearchBar) -> Harness<'static, HeaderState> {
    let mut harness = Harness::builder().with_size(HEADER_HARNESS).build_ui_state(
        |ui, state| {
            if !state.fonts {
                crate::theme::fonts::install(ui.ctx(), &crate::platform::FontFiles::embedded());
                state.theme.apply(ui.ctx());
                state.fonts = true;
                return;
            }

            let nav = chrome::header(ui, &state.theme, state.header, &mut state.search);
            if nav.is_some() {
                state.action = nav;
            }
        },
        HeaderState { header, theme: Theme::dark(), action: None, fonts: false, search },
    );
    harness.run();
    harness
}

#[test]
fn over_the_player_the_header_opens_settings() {
    let header = chrome::Header { has_settings: true, is_settings_open: false };
    let mut harness = header_harness_with(header, SearchBar::default());
    harness.get_by_role_and_label(Role::Button, t!("nav.settings").as_ref()).click();

    harness.run();
    assert_eq!(harness.state().action, Some(NavAction::OpenSettings));
}

#[test]
fn beside_the_side_menu_the_header_has_no_buttons_of_the_menu() {
    let harness = header_harness(SearchBar::default());

    for label in [t!("nav.settings"), t!("nav.back")] {
        assert!(harness.query_by_role_and_label(Role::Button, label.as_ref()).is_none(), "{label}");
    }
}

#[test]
fn header_search_enter_opens_search() {
    let mut harness = header_harness(SearchBar::default());
    harness.get_by_role_and_label(Role::TextInput, t!("search.placeholder").as_ref()).click();

    harness.run();
    let placeholder = t!("search.placeholder");
    let field = harness.get_by_role_and_label(Role::TextInput, placeholder.as_ref());

    field.focus();
    field.type_text("dune");

    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();

    assert_eq!(harness.state().action, Some(NavAction::OpenSearch { query: String::from("dune") }));
}

#[test]
fn header_history_click_opens_search() {
    let mut harness = header_harness(SearchBar::with_history(vec![String::from("dune")]));

    harness.get_by_role_and_label(Role::TextInput, t!("search.placeholder").as_ref()).click();

    harness.run();
    harness.get_by_role_and_label(Role::Button, "dune").click();

    harness.run();
    assert_eq!(harness.state().action, Some(NavAction::OpenSearch { query: String::from("dune") }));
}

#[test]
fn header_search_click_outside_closes_history() {
    let mut harness = header_harness(SearchBar::with_history(vec![String::from("dune")]));

    harness.get_by_role_and_label(Role::TextInput, t!("search.placeholder").as_ref()).click();

    harness.run();
    harness.get_by_role_and_label(Role::Button, "dune");

    let away = egui::pos2(20.0, 120.0);
    harness.hover_at(away);
    harness.drag_at(away);
    harness.drop_at(away);
    harness.run();

    assert!(harness.query_by_role_and_label(Role::Button, "dune").is_none());
}

#[test]
fn header_search_is_window_centered() {
    let harness = header_harness(SearchBar::default());
    let edit = harness.get_by_role_and_label(Role::TextInput, t!("search.placeholder").as_ref()).rect();

    let field_center = edit.right() - search::SEARCH_W / 2.0;
    let window_center = HEADER_HARNESS.x / 2.0;

    assert!((field_center - window_center).abs() < 4.0, "search field center {field_center}, window {window_center}");
}
