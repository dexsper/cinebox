//! The D-pad over the whole app on a TV, with services that never leave the
//! machine. A screen's map lists every focus stop and where each arrow takes
//! it from there; it is kept in `dpad/` beside this file, so any change to
//! navigation shows up in review as a diff of that map.
//!
//! `DPAD_MAPS=update cargo test -p cinebox dpad` rewrites the maps.

mod home;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use egui::{Id, Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;

use crate::app::App;
use crate::platform::{Device, Host, Profile};
use crate::services::Services;
use crate::widgets::{focus, rail};

/// A 1080p TV lays out 1280 points wide.
const SCREEN: egui::Vec2 = vec2(1280.0, 720.0);
/// How long a screen may take to read its data from the in-memory database.
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);
const ARROWS: [(Key, &str); 4] =
    [(Key::ArrowUp, "up"), (Key::ArrowDown, "down"), (Key::ArrowLeft, "left"), (Key::ArrowRight, "right")];

/// A TV that plays no sounds and has no keyboard or microphone.
struct QuietTv;

impl Device for QuietTv {}

/// The app on a TV, and the locale held for as long as it reads its labels.
struct Tv {
    harness: Harness<'static, Running>,
    _locale: MutexGuard<'static, ()>,
}

/// The app once the harness gave it a context, run the way eframe runs it.
struct Running {
    app: Option<App>,
    frame: eframe::Frame,
}

/// Where a stop sits: the maps' checks treat each part of the screen apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Rail,
    Header,
    Page,
}

#[derive(Clone)]
struct Stop {
    id: Id,
    name: String,
    part: Part,
}

/// Every stop of a screen, in reading order, and where each arrow leads from it.
struct Map {
    start: Option<usize>,
    stops: Vec<Stop>,
    /// `moves[stop][arrow]`, `None` where focus stays.
    moves: Vec<[Option<usize>; 4]>,
}

impl Tv {
    fn new(services: Services) -> Self {
        let locale = crate::i18n::lock_locale();
        let host = Host { profile: Profile::tv(), device: Arc::new(QuietTv), player: None };
        let mut boot = Some((host, services));
        let running = Running { app: None, frame: eframe::Frame::_new_kittest() };
        let builder = Harness::builder().with_size(SCREEN);
        let harness = builder.build_ui_state(
            move |ui, running: &mut Running| {
                // Fonts the app installs only paint from the next frame on.
                if let Some((tv, offline)) = boot.take() {
                    running.app = Some(App::for_tests(ui.ctx(), tv, offline));
                    return;
                }

                running.run(ui);
            },
            running,
        );

        Self { harness, _locale: locale }
    }

    /// One frame through the hook eframe runs before the app sees its input.
    fn frame(&mut self) {
        let ctx = self.harness.ctx.clone();
        let mut input = std::mem::take(self.harness.input_mut());
        if let Some(app) = self.harness.state_mut().app.as_mut() {
            eframe::App::raw_input_hook(app, &ctx, &mut input);
        }

        *self.harness.input_mut() = input;
        self.harness.step();
    }

    /// Enough frames for focus to move in, a page to glide and the rail to open.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame();
        }
    }

    fn press(&mut self, key: Key) {
        for pressed in [true, false] {
            let modifiers = egui::Modifiers::NONE;
            let event = egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.harness.input_mut().events.push(event);
        }

        self.settle();
    }

    /// Frames until the screen shows `count` stops or more: its data comes from
    /// the database on another thread.
    fn wait_for_stops(&mut self, count: usize) {
        let started = Instant::now();
        while focus::stops(&self.harness.ctx).len() < count {
            assert!(started.elapsed() < LOAD_TIMEOUT, "the screen never showed {count} focus stops");
            std::thread::sleep(Duration::from_millis(10));
            self.frame();
        }

        self.settle();
    }

    fn focused(&self) -> Option<Id> {
        self.harness.ctx.memory(egui::Memory::focused)
    }

    fn focus_on(&mut self, id: Id) {
        self.harness.ctx.memory_mut(|mem| mem.request_focus(id));
        self.settle();
    }

    /// The stops on screen now, named by what a screen reader would say.
    fn stops(&self) -> Vec<Stop> {
        let ids = focus::stops(&self.harness.ctx);
        let mut labels = HashMap::new();
        for node in self.harness.root().children_recursive() {
            let node = node.accesskit_node();
            let label = node.label().unwrap_or_else(|| format!("{:?}", node.role()));
            labels.insert(node.locate().0, label);
        }

        let [field, _] = crate::widgets::search::stop_ids();
        let header = focus::group_of(&self.harness.ctx, field);
        let mut seen = HashMap::<String, usize>::new();
        let mut stops = Vec::with_capacity(ids.len());
        for id in ids {
            let label = labels.get(&id.accesskit_id()).cloned();
            let label = label.unwrap_or_else(|| String::from("(no label)"));
            let count = seen.entry(label.clone()).or_default();
            *count += 1;

            let name = if *count == 1 { label } else { format!("{label} #{count}") };
            stops.push(Stop { id, name, part: part_of(id, &header) });
        }

        stops
    }

    /// Where the first press lands, then every arrow from every stop, each
    /// from the stop as focus left it there.
    fn map(&mut self) -> Map {
        let stops = self.stops();
        let index = |id: Id| stops.iter().position(|stop| stop.id == id);

        self.press(Key::ArrowDown);
        let start = self.focused().and_then(index);

        let mut moves = Vec::with_capacity(stops.len());
        for stop in &stops {
            let mut row = [None; 4];
            for (slot, (arrow, _)) in row.iter_mut().zip(ARROWS) {
                self.focus_on(stop.id);
                assert_eq!(self.focused(), Some(stop.id), "{} cannot take the focus", stop.name);

                self.press(arrow);
                let landed = self.focused().filter(|&to| to != stop.id);
                *slot = landed.and_then(index);
            }

            moves.push(row);
        }

        Map { start, stops, moves }
    }
}

impl Running {
    /// `logic`, then `ui` over the whole screen rather than inside the harness's margin.
    fn run(&mut self, ui: &mut egui::Ui) {
        let Some(app) = self.app.as_mut() else {
            return;
        };

        let screen = ui.ctx().content_rect();
        eframe::App::logic(app, ui.ctx(), &mut self.frame);
        ui.scope_builder(egui::UiBuilder::new().max_rect(screen), |ui| {
            ui.set_clip_rect(screen);
            eframe::App::ui(app, ui, &mut self.frame);
        });
    }
}

impl Map {
    fn name(&self, stop: Option<usize>) -> &str {
        stop.map_or("·", |stop| &self.stops[stop].name)
    }

    /// One line a stop: `name  ↑ to  ↓ to  ← to  → to`, `·` where focus stays.
    fn render(&self) -> String {
        let width = self.stops.iter().map(|stop| stop.name.chars().count()).max().unwrap_or(0);
        let mut lines = vec![format!("start: {}", self.name(self.start)), String::new()];
        for (stop, row) in self.stops.iter().zip(&self.moves) {
            let [up, down, left, right] = row.map(|to| self.name(to));
            let name = &stop.name;
            lines.push(format!("{name:<width$}  ↑ {up}  ↓ {down}  ← {left}  → {right}"));
        }

        lines.join("\n") + "\n"
    }

    /// Stops reachable from `from` by any arrows.
    fn reachable(&self, from: usize) -> Vec<bool> {
        let mut seen = vec![false; self.stops.len()];
        let mut queue = vec![from];
        while let Some(stop) = queue.pop() {
            if std::mem::replace(&mut seen[stop], true) {
                continue;
            }

            queue.extend(self.moves[stop].iter().flatten());
        }

        seen
    }

    /// What breaks the rules every screen keeps, one line each.
    fn broken_rules(&self) -> Vec<String> {
        let mut broken = Vec::new();
        self.check_reach(&mut broken);
        self.check_moves(&mut broken);

        broken
    }

    /// Every stop can be reached, and from every stop the side menu and the header can.
    fn check_reach(&self, broken: &mut Vec<String>) {
        let Some(start) = self.start else {
            broken.push(String::from("the first press placed no focus"));
            return;
        };

        let from_start = self.reachable(start);
        for (stop, reached) in self.stops.iter().zip(from_start) {
            if !reached {
                broken.push(format!("{} cannot be reached from the start", stop.name));
            }
        }

        let parts = [Part::Rail, Part::Header].into_iter();
        let shown = parts.filter(|&part| self.stops.iter().any(|stop| stop.part == part)).collect::<Vec<_>>();
        for (index, stop) in self.stops.iter().enumerate() {
            let reach = self.reachable(index);
            for &part in &shown {
                let mut reached = self.stops.iter().zip(&reach).filter(|(_, reached)| **reached);
                if !reached.any(|(to, _)| to.part == part) {
                    broken.push(format!("{} never gets to the {part:?}", stop.name));
                }
            }
        }
    }

    fn check_moves(&self, broken: &mut Vec<String>) {
        for (stop, row) in self.stops.iter().zip(&self.moves) {
            for ((_, arrow), to) in ARROWS.iter().zip(row) {
                let Some(to) = to.map(|to| &self.stops[to]) else {
                    continue;
                };

                if let Some(rule) = rule_broken(stop.part, arrow, to.part) {
                    broken.push(format!("{} {arrow} → {}: {rule}", stop.name, to.name));
                }
            }
        }
    }
}

/// The rule a move from one part of the screen by `arrow` into another breaks, if any.
fn rule_broken(from: Part, arrow: &str, to: Part) -> Option<&'static str> {
    match (from, arrow, to) {
        (Part::Rail, "left", _) => Some("nothing is left of the side menu"),
        (Part::Rail, "down", Part::Page) => Some("down the side menu stays in it"),
        (Part::Header, "left" | "right", Part::Page) => Some("along the header stays in it"),
        (Part::Page, "left" | "right", Part::Header) => Some("sideways on the page never jumps to the header"),
        _ => None,
    }
}

fn part_of(stop: Id, header: &[Id]) -> Part {
    if rail::is_item(stop) {
        return Part::Rail;
    }

    if header.contains(&stop) {
        return Part::Header;
    }

    Part::Page
}

/// Compares `map` with the one kept as `dpad/<name>.txt`, or writes it there
/// with `DPAD_MAPS=update`.
fn check_map(name: &str, map: &Map) {
    let kept = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ui_tests/dpad");
    let path = kept.join(format!("{name}.txt"));
    let actual = map.render();
    if std::env::var("DPAD_MAPS").as_deref() == Ok("update") {
        let written = std::fs::write(&path, &actual);
        written.unwrap_or_else(|error| panic!("cannot write {}: {error}", path.display()));
        return;
    }

    let expected = std::fs::read_to_string(&path).unwrap_or_default();
    if expected == actual {
        return;
    }

    let diff = line_diff(&expected, &actual);
    panic!("the D-pad map of {name} changed; if that is meant, rerun with DPAD_MAPS=update\n{diff}");
}

/// The lines that differ, as `- was` and `+ is`: a map keeps one line a stop.
fn line_diff(expected: &str, actual: &str) -> String {
    let old = expected.lines().collect::<Vec<_>>();
    let new = actual.lines().collect::<Vec<_>>();
    let mut diff = Vec::new();
    for line in 0..old.len().max(new.len()) {
        let was = old.get(line).copied();
        let is = new.get(line).copied();
        if was == is {
            continue;
        }

        if let Some(was) = was {
            diff.push(format!("- {was}"));
        }

        if let Some(is) = is {
            diff.push(format!("+ {is}"));
        }
    }

    diff.join("\n")
}
