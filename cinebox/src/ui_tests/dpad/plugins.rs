//! Settings, Plugins on a TV: the D-pad on the page of a plugin and back to the list.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cinebox_core::Store;
use egui::{Event, Id, Key, Modifiers, MouseWheelUnit, Pos2, TouchPhase, vec2};
use egui_kittest::kittest::Queryable;
use rust_i18n::t;

use super::Tv;
use crate::platform::{Device, DeviceEvent, FilePick, FileRequest};
use crate::services::plugins::Plugins;
use crate::services::{Services, db_block_on};
use crate::widgets::focus;

/// How long a plugin may take to be read, compiled and started.
pub(crate) const PATIENCE: Duration = Duration::from_secs(20);
/// Settings of the plugin above its button: more than fit on a TV.
const TOGGLES: usize = 16;

/// A TV with a file picker, in which the user always picks the same plugin.
struct PluginPicker {
    picked: Mutex<Option<FilePick>>,
}

impl Device for PluginPicker {
    fn can_pick_file(&self) -> bool {
        true
    }

    fn pick_file(&self, _request: &FileRequest) {
        let pick = FilePick::Picked { name: "index.ts".to_owned(), contents: source().into_bytes() };
        *self.picked.lock().unwrap() = Some(pick);
    }

    fn poll_event(&self) -> Option<DeviceEvent> {
        self.picked.lock().unwrap().take().map(DeviceEvent::File)
    }
}

/// A folder of its own for one test, removed with it.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        // The database may still be closing; the system cleans its temporary folder up anyway.
        drop(std::fs::remove_dir_all(&self.0));
    }
}

fn source() -> String {
    let toggles: Vec<_> = (0..TOGGLES).map(|n| format!("t{n}: {{ type: 'toggle', title: 'Toggle {n}' }},")).collect();
    let toggles = toggles.concat();

    format!(
        "import {{ definePlugin }} from 'cinebox';
        export default definePlugin({{
          id: 'com.example.tv', name: 'TV channels', version: '1.2.0', api: 1, hosts: [],
          settings: {{
            {toggles}
            fail: {{ type: 'action', title: 'Log in', run: () => {{ throw new Error('no such user'); }} }},
          }},
          extensions: {{ search: {{ channels: {{ title: 'Channels', find: () => ({{ items: [] }}) }} }} }},
        }});"
    )
}

/// Settings open on the page of a plugin that was just installed.
fn tv_at_plugin(name: &str) -> (Tv, Folder) {
    let path = std::env::temp_dir().join(format!("cinebox-dpad-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();

    let mut services = Services::test_with_db(db_block_on(Store::memory()).unwrap().into());
    services.settings.general.onboarded = true;
    services.plugins = Plugins::new(Some(path.clone()));

    let mut tv = Tv::with_device(services, Arc::new(PluginPicker { picked: Mutex::new(None) }));
    tv.frame();

    choose(&mut tv, &t!("settings.title"));
    choose(&mut tv, &t!("settings.plugins"));
    choose(&mut tv, &t!("plugins.add_file"));
    choose(&mut tv, &t!("plugins.install"));
    wait_for(&mut tv, "Log in");

    (tv, Folder(path))
}

pub(crate) fn place_of(tv: &Tv, label: &str) -> Option<Pos2> {
    tv.harness.query_all_by_label(label).last().map(|node| node.rect().center())
}

/// The stop called `label`, or else the one with the label in it: a row has no name of its own.
pub(crate) fn stop_at(tv: &Tv, label: &str) -> Option<Id> {
    // The labels of the open side menu lie over the tiles of the page.
    if let Some(called) = tv.stops().into_iter().rfind(|stop| stop.name == label) {
        return Some(called.id);
    }

    let place = place_of(tv, label)?;
    let stops = focus::placed(&tv.harness.ctx);

    stops.into_iter().rfind(|stop| stop.rect.contains(place)).map(|stop| stop.id)
}

pub(crate) fn wait_for(tv: &mut Tv, label: &str) {
    let started_at = Instant::now();

    while place_of(tv, label).is_none() {
        assert!(started_at.elapsed() < PATIENCE, "waited too long for {label}");
        std::thread::sleep(Duration::from_millis(10));
        tv.frame();
    }

    tv.settle_fully();
}

pub(crate) fn choose(tv: &mut Tv, label: &str) {
    wait_for(tv, label);
    let stop = stop_at(tv, label).unwrap_or_else(|| panic!("the D-pad does not stop on {label}"));

    tv.focus_on(stop);
    tv.press(Key::Enter);
}

/// Brings it into view.
pub(crate) fn scroll_to(tv: &mut Tv, label: &str) {
    wait_for(tv, label);
    tv.harness.query_all_by_label(label).last().unwrap().scroll_to_me();
    tv.settle();
    tv.settle_fully();

    // A shelf on a phone has only scrolled along itself.
    let screen = tv.harness.ctx.content_rect();
    let hidden = tv.harness.query_all_by_label(label).last().unwrap().rect().bottom() - screen.bottom();
    if hidden <= 0.0 {
        return;
    }

    tv.point_at(screen.center());
    tv.harness.input_mut().events.push(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, -hidden),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    tv.settle();
    tv.settle_fully();
}

/// A click or a touch. Scrolls to it first.
pub(crate) fn tap(tv: &mut Tv, label: &str) {
    scroll_to(tv, label);
    // The side menu lies over the page for as long as a mouse is on it.
    tv.point_at(tv.harness.ctx.content_rect().center());
    tv.harness.query_all_by_label(label).last().unwrap().click();
    tv.settle();
}

/// Presses the arrow until the D-pad is on `label`.
pub(crate) fn go_to(tv: &mut Tv, arrow: Key, label: &str) {
    for _ in 0..3 * TOGGLES {
        if tv.focused().is_some() && tv.focused() == stop_at(tv, label) {
            return;
        }

        tv.press(arrow);
        tv.settle_fully();
    }

    panic!("the D-pad does not reach {label}");
}

#[test]
fn a_button_stays_in_view_when_its_result_appears_above_the_page() {
    let (mut tv, _folder) = tv_at_plugin("view");
    go_to(&mut tv, Key::ArrowDown, "Log in");
    assert_eq!(tv.focus_problem(), None);

    tv.press(Key::Enter);
    wait_for(&mut tv, "Plugin error. no such user");

    assert_eq!(tv.focused(), stop_at(&tv, "Log in"));
    assert_eq!(tv.focus_problem(), None);
}

#[test]
fn back_from_the_page_of_a_plugin_returns_to_its_row() {
    let (mut tv, _folder) = tv_at_plugin("row");
    go_to(&mut tv, Key::ArrowUp, "\u{e5c4}");

    tv.back();
    tv.settle_fully();

    assert_eq!(tv.focused(), stop_at(&tv, "1.2.0 · index.ts"));
}
