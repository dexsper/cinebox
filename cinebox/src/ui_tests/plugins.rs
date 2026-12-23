//! Settings, Plugins: from a picked file to an installed plugin and back to an empty list.

use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use cinebox_plugins::PluginId;
use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_material_icons::icons::ICON_ARROW_BACK;
use rust_i18n::t;

use crate::app::nav::NavAction;
use crate::platform::{self, Device, FilePick, FontFiles, Host, Profile};
use crate::screens::SettingsScreen;
use crate::services::plugins::Plugins;
use crate::services::{Services, db_block_on};
use crate::theme::Theme;

const PATIENCE: Duration = Duration::from_secs(20);
const PLUGIN: &str = r#"
import { definePlugin } from "cinebox";

export default definePlugin({
  id: "com.example.tv",
  name: "TV channels",
  version: "1.2.0",
  api: 1,
  hosts: ["api.example.com"],
  settings: {
    fast: { type: "toggle", title: "Fast start" },
    fail: { type: "action", title: "Log in", run: () => { throw new Error("no such user"); } },
  },
  extensions: {
    search: { channels: { title: "Channels", find: () => ({ items: [] }) } },
  },
});
"#;

/// Can show a file dialog. What the user picks there comes from [`pick`].
struct FileDevice;

impl Device for FileDevice {
    fn can_pick_file(&self) -> bool {
        true
    }
}

/// A folder of its own for one test, removed with it.
pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("cinebox-ui-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();

        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // The database may still be closing; the system cleans its temporary folder up anyway.
        drop(std::fs::remove_dir_all(&self.0));
    }
}

struct Drawer {
    /// The texts are looked up in the language that other tests change.
    _locale: MutexGuard<'static, ()>,
    services: Services,
    screen: SettingsScreen,
    theme: Theme,
    has_fonts: bool,
}

fn drawer(folder: &Path) -> Harness<'static, Drawer> {
    let locale = crate::i18n::lock_locale();
    let db = db_block_on(cinebox_core::Store::memory()).unwrap();
    let mut services = Services::test_with_db(db.into());
    services.plugins = Plugins::new(Some(folder.to_owned()));

    let mut screen = SettingsScreen::default();
    screen.toggle(0.0);
    let state = Drawer { _locale: locale, services, screen, theme: Theme::dark(), has_fonts: false };

    let mut harness = Harness::builder().with_size(vec2(1280.0, 800.0)).build_ui_state(
        |ui, state| {
            if !state.has_fonts {
                let fonts = FontFiles::embedded();
                crate::theme::fonts::install(ui.ctx(), &fonts);
                let host = Host { profile: Profile::desktop(), device: Arc::new(FileDevice), player: None, fonts };
                platform::install(ui.ctx(), host);
                state.theme.apply(ui.ctx());
                ui.ctx().plugin_or_default::<egui_async::EguiAsyncPlugin>();
                state.has_fonts = true;
                return;
            }

            state.services.plugins.poll(&state.services.settings);
            let action = state.screen.ui(ui, &mut state.services, &state.theme);

            if action == Some(NavAction::GoBack) {
                state.screen.on_back(ui.input(|input| input.time));
            }
        },
        state,
    );

    harness.run_steps(30);
    harness
}

/// Lets frames pass until `is_there`, which waits for the disk and the plugin's own thread.
fn wait_until(harness: &mut Harness<'_, Drawer>, what: &str, is_there: impl Fn(&Harness<'_, Drawer>) -> bool) {
    let started_at = Instant::now();

    while !is_there(harness) {
        assert!(started_at.elapsed() < PATIENCE, "waited too long for {what}");
        std::thread::sleep(Duration::from_millis(10));
        harness.step();
    }

    harness.run_steps(3);
}

fn shows(harness: &Harness<'_, Drawer>, text: &str) -> bool {
    harness.query_all_by_label_contains(text).next().is_some()
}

fn wait_for(harness: &mut Harness<'_, Drawer>, text: &str) {
    wait_until(harness, text, |harness| shows(harness, text));
}

fn press(harness: &mut Harness<'_, Drawer>, label: &str) {
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.run_steps(3);
}

fn click_plugins(harness: &mut Harness<'_, Drawer>) {
    harness.get_by_label(&t!("settings.plugins")).click();
    harness.run_steps(3);
}

fn open_plugins(harness: &mut Harness<'_, Drawer>) {
    click_plugins(harness);
    wait_for(harness, &t!("plugins.none"));
}

/// Opens or closes the drawer and lets it slide all the way.
fn toggle(harness: &mut Harness<'_, Drawer>) {
    let now = harness.ctx.input(|input| input.time);
    harness.state_mut().screen.toggle(now);
    harness.run_steps(30);
}

fn pick(harness: &mut Harness<'_, Drawer>, name: &str, contents: &str) {
    press(harness, &t!("plugins.add_file"));

    let file = FilePick::Picked { name: name.to_owned(), contents: contents.into() };
    harness.state_mut().services.picked_file = Some(file);
}

fn plugin() -> PluginId {
    PluginId::parse("com.example.tv").unwrap()
}

#[test]
fn a_plugin_from_a_file_is_installed_only_after_consent() {
    let folder = Folder::new("install");
    let mut harness = drawer(&folder.0);
    open_plugins(&mut harness);

    pick(&mut harness, "index.ts", PLUGIN);
    wait_for(&mut harness, &t!("plugins.installation"));

    assert!(shows(&harness, "TV channels"));
    assert!(shows(&harness, "api.example.com"));
    let registry = harness.state().services.plugins.registry().unwrap().clone();
    assert!(registry.installed().is_empty(), "looking at a plugin does not install it");

    press(&mut harness, &t!("plugins.install"));
    wait_for(&mut harness, "Log in");

    assert!(registry.plugin(&plugin()).unwrap().is_on());
}

#[test]
fn the_page_of_a_plugin_runs_its_buttons_and_removes_it() {
    let folder = Folder::new("page");
    let mut harness = drawer(&folder.0);
    open_plugins(&mut harness);
    pick(&mut harness, "index.ts", PLUGIN);
    wait_for(&mut harness, &t!("plugins.installation"));
    press(&mut harness, &t!("plugins.install"));
    wait_for(&mut harness, "Log in");

    press(&mut harness, "Log in");
    wait_for(&mut harness, "no such user");

    press(&mut harness, &t!("plugins.remove"));
    wait_for(&mut harness, &t!("plugins.removal"));
    press(&mut harness, &t!("plugins.remove"));
    wait_for(&mut harness, &t!("plugins.none"));

    let state = harness.state();
    assert_eq!(state.services.plugins.registry().unwrap().installed(), []);
}

#[test]
fn back_leaves_the_pages_of_plugins_one_by_one() {
    let folder = Folder::new("back");
    let mut harness = drawer(&folder.0);
    open_plugins(&mut harness);
    pick(&mut harness, "index.ts", PLUGIN);
    wait_for(&mut harness, &t!("plugins.installation"));

    assert!(harness.state_mut().screen.on_back(100.0));
    harness.run_steps(3);
    assert!(shows(&harness, &t!("plugins.none")), "Back refuses the plugin");

    assert!(harness.state_mut().screen.on_back(100.0));
    harness.run_steps(3);

    assert!(shows(&harness, &t!("settings.tmdb_hint")), "Back leaves the plugins for the categories");
    assert!(harness.state().screen.is_open());
}

#[test]
fn the_arrow_leaves_the_consent_page_and_then_the_plugins() {
    let folder = Folder::new("arrow");
    let mut harness = drawer(&folder.0);
    open_plugins(&mut harness);

    pick(&mut harness, "index.ts", PLUGIN);
    wait_for(&mut harness, &t!("plugins.installation"));

    press(&mut harness, ICON_ARROW_BACK.codepoint);
    assert!(shows(&harness, &t!("plugins.none")), "the arrow refuses the plugin");

    press(&mut harness, ICON_ARROW_BACK.codepoint);
    assert!(shows(&harness, &t!("settings.tmdb_hint")), "the arrow leaves the plugins for the categories");
}

#[test]
fn closing_the_drawer_forgets_the_page_of_a_plugin() {
    let folder = Folder::new("closed");
    let mut harness = drawer(&folder.0);

    open_plugins(&mut harness);
    pick(&mut harness, "index.ts", PLUGIN);

    wait_for(&mut harness, &t!("plugins.installation"));
    press(&mut harness, &t!("plugins.install"));

    wait_for(&mut harness, "Log in");
    press(&mut harness, "Log in");
    wait_for(&mut harness, "no such user");

    toggle(&mut harness);
    toggle(&mut harness);
    assert!(shows(&harness, &t!("settings.tmdb_hint")), "the drawer opens on the categories");

    click_plugins(&mut harness);
    assert!(shows(&harness, &t!("plugins.add_file")), "the plugins open on their list");
    assert!(shows(&harness, "TV channels"));
    assert!(!shows(&harness, "no such user"), "the list says nothing of the page that was left");
}

#[test]
fn a_file_that_is_no_plugin_says_so() {
    let folder = Folder::new("wrong");
    let mut harness = drawer(&folder.0);

    open_plugins(&mut harness);
    pick(&mut harness, "photo.jpg", "not a plugin");
    wait_for(&mut harness, &t!("error.plugin_not_a_plugin"));
}

#[test]
fn a_plugin_that_does_not_start_is_quoted() {
    let folder = Folder::new("quoted");
    let mut harness = drawer(&folder.0);

    open_plugins(&mut harness);
    pick(&mut harness, "index.ts", &format!("{PLUGIN}\nthrow new Error('no config');"));

    wait_for(&mut harness, &format!("{}. no config", t!("error.plugin_does_not_start")));
}

#[test]
fn the_remote_stays_on_a_button_when_its_result_appears_above() {
    let folder = Folder::new("remote");
    let mut harness = drawer(&folder.0);

    open_plugins(&mut harness);
    pick(&mut harness, "index.ts", PLUGIN);

    wait_for(&mut harness, &t!("plugins.installation"));
    press(&mut harness, &t!("plugins.install"));
    wait_for(&mut harness, "Log in");

    harness.get_by_role_and_label(Role::Button, "Log in").focus();
    harness.run_steps(3);
    harness.key_press(Key::Enter);

    wait_for(&mut harness, "no such user");
    assert!(harness.get_by_role_and_label(Role::Button, "Log in").accesskit_node().is_focused());
}

#[test]
fn a_file_picked_after_leaving_the_plugins_is_ignored() {
    let folder = Folder::new("late");
    let mut harness = drawer(&folder.0);

    open_plugins(&mut harness);
    press(&mut harness, &t!("plugins.add_file"));

    assert!(harness.state_mut().screen.on_back(100.0));
    harness.state_mut().services.picked_file = Some(FilePick::TooBig);
    harness.run_steps(3);

    open_plugins(&mut harness);
    assert!(!shows(&harness, &t!("error.plugin_too_big")));
}

#[test]
fn nothing_is_created_until_somebody_adds_a_plugin() {
    let folder = Folder::new("untouched");
    let mut harness = drawer(&folder.0);
    open_plugins(&mut harness);

    assert!(harness.state().services.plugins.registry().is_none());
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 0);
}
