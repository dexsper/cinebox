//! Settings: what is typed into a field is saved in its own section, however the user leaves the page.

use std::sync::MutexGuard;

use cinebox_core::Settings;
use egui::accesskit::Role;
use egui::{Event, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use egui_material_icons::icons::ICON_ARROW_BACK;
use rust_i18n::t;

use crate::app::nav::{NavAction, SettingsPage};
use crate::screens::SettingsScreen;
use crate::services::{Services, db_block_on};
use crate::theme::Theme;
use crate::widgets::field::COMMIT_IDLE;

/// A frame of a real screen: at a longer one the pause after typing would save the text before the click.
const FRAME: f32 = 1.0 / 60.0;

struct Drawer {
    /// The texts are looked up in the language that other tests change.
    _locale: MutexGuard<'static, ()>,
    services: Services,
    screen: SettingsScreen,
    theme: Theme,
    has_fonts: bool,
}

/// The drawer open on `page`.
fn drawer_at(page: SettingsPage) -> Harness<'static, Drawer> {
    let locale = crate::i18n::lock_locale();
    let db = db_block_on(cinebox_core::Store::memory()).unwrap();
    let services = Services::test_with_db(db.into());
    let mut screen = SettingsScreen::default();
    screen.open_at(page, 0.0);
    let state = Drawer { _locale: locale, services, screen, theme: Theme::dark(), has_fonts: false };

    let mut harness = Harness::builder().with_size(vec2(1280.0, 800.0)).with_step_dt(FRAME).build_ui_state(draw, state);
    harness.run_steps(60);

    harness
}

fn draw(ui: &mut egui::Ui, state: &mut Drawer) {
    if !state.has_fonts {
        crate::theme::fonts::install(ui.ctx(), &crate::platform::FontFiles::embedded());
        state.theme.apply(ui.ctx());
        ui.ctx().plugin_or_default::<egui_async::EguiAsyncPlugin>();
        state.has_fonts = true;
        return;
    }

    let action = state.screen.ui(ui, &mut state.services, &state.theme);

    if action == Some(NavAction::GoBack) {
        state.screen.on_back(ui.input(|input| input.time));
    }
}

fn settings<'a>(harness: &'a Harness<'_, Drawer>) -> &'a Settings {
    &harness.state().services.settings
}

/// Types into an empty field and clicks the arrow in the header at once.
fn type_and_leave(harness: &mut Harness<'_, Drawer>, role: Role, text: &str) {
    harness.get_by_role(role).click();
    harness.run_steps(3);

    harness.input_mut().events.push(Event::Text(text.to_owned()));
    harness.step();

    harness.get_by_role_and_label(Role::Button, ICON_ARROW_BACK.codepoint).click();
    harness.run_steps(3);
}

/// Opens another section and stays there for longer than it takes to save by itself.
fn stay_in(harness: &mut Harness<'_, Drawer>, section: &str) {
    harness.get_by_label(section).click();
    harness.run_steps(3);

    let now = harness.ctx.input(|input| input.time);
    while harness.ctx.input(|input| input.time) < now + 2.0 * COMMIT_IDLE {
        harness.step();
    }
}

#[test]
fn an_address_typed_right_before_the_arrow_is_saved_in_its_own_section() {
    let mut harness = drawer_at(SettingsPage::Parser);
    let torrserver = settings(&harness).torrserver.url.clone();

    type_and_leave(&mut harness, Role::TextInput, "http://parser:9117");
    assert_eq!(settings(&harness).parser.url, "http://parser:9117");

    stay_in(&mut harness, &t!("settings.torrserver"));
    assert_eq!(settings(&harness).torrserver.url, torrserver);
}

#[test]
fn a_key_typed_right_before_the_arrow_is_saved_in_its_own_section() {
    let mut harness = drawer_at(SettingsPage::Parser);

    type_and_leave(&mut harness, Role::PasswordInput, "parser-key");
    assert_eq!(settings(&harness).parser.api_key.expose(), "parser-key");

    stay_in(&mut harness, &t!("settings.tmdb"));
    assert_eq!(settings(&harness).tmdb.api_key.expose(), "");
}
