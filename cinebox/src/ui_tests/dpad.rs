//! The D-pad over the whole app on a TV, with services that never leave the
//! machine. A screen's map lists every focus stop and where each arrow takes
//! it from there; it is kept in `dpad/` beside this file, so any change to
//! navigation shows up in review as a diff of that map.
//!
//! The rules a map is checked against come from the spatial navigation that
//! TV platforms have shipped for years: Android's `FocusFinder` and TV design
//! guidance, the W3C CSS Spatial Navigation draft and its tests, BBC's `lrud`.
//!
//! `DPAD_MAPS=update cargo test -p cinebox dpad` rewrites the maps.

mod cards;
mod changes;
mod filters;
mod home;
mod lost;
mod menu;
mod mixed;
mod paths;
pub(super) mod plugins;
mod walks;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use egui::{Id, Key, Pos2, Rangef, Rect, Vec2, ViewportCommand, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;

use crate::app::App;
use crate::platform::{Device, FontFiles, Host, Profile};
use crate::services::Services;
use crate::widgets::{focus, rail, scroll};

/// A 1080p TV lays out 1280 points wide.
const SCREEN: Vec2 = vec2(1280.0, 720.0);
/// How long a screen may take to read its data from the in-memory database.
const LOAD_TIMEOUT: Duration = Duration::from_secs(10);
const ARROWS: [Arrow; 4] = [Arrow::Up, Arrow::Down, Arrow::Left, Arrow::Right];
/// More than any scroll needs to come to rest in the harness's quarter-second frames.
const MOST_SETTLING_FRAMES: usize = 60;
/// Layout rounding: edges this close count as touching.
const EDGE_SLACK: f32 = 0.5;

/// A TV that plays no sounds and has no keyboard or microphone.
struct QuietTv;

impl Device for QuietTv {}

/// The app on a TV, and the locale held for as long as it reads its labels.
pub(super) struct Tv {
    pub(super) harness: Harness<'static, Running>,
    /// The app asked the system to close it, as Back does at the root.
    is_closed: bool,
    _locale: MutexGuard<'static, ()>,
}

/// The app once the harness gave it a context, run the way eframe runs it.
pub(super) struct Running {
    app: Option<App>,
    frame: eframe::Frame,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Arrow {
    Up,
    Down,
    Left,
    Right,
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
    /// The scroll areas it sits in, outermost first.
    areas: Vec<Id>,
    /// Arriving in its group from outside lands here, like the menu's current item.
    is_entry: bool,
}

/// Where every stop was and what each scroll area showed, the moment an arrow was pressed.
struct Scene {
    /// Each stop's rect, in [`Map::stops`] order.
    rects: Vec<Rect>,
    areas: HashMap<Id, scroll::AreaShape>,
}

/// One arrow pressed on one stop.
struct Press {
    /// `None` where focus stays.
    to: Option<usize>,
    scene: Scene,
}

/// An arrow and then the opposite one, from a stop, that ends elsewhere.
struct Trip {
    from: usize,
    arrow: Arrow,
    there: usize,
    /// `None` where focus left every stop.
    back: Option<usize>,
}

/// A band across the page: a shelf with its heading, or a stop alone on the page.
struct Row {
    band: Rangef,
    stops: Vec<usize>,
}

/// One move of a map, with the screen it was pressed on.
struct Jump<'scene> {
    from: usize,
    to: usize,
    arrow: Arrow,
    scene: &'scene Scene,
}

/// Every stop of a screen, in reading order, and where each arrow leads from it.
struct Map {
    start: Option<usize>,
    stops: Vec<Stop>,
    /// `presses[stop][arrow]`, arrows in [`ARROWS`] order.
    presses: Vec<[Press; 4]>,
    /// Arrows the opposite arrow does not undo: kept in the map as warnings, since
    /// no platform promises it, yet a lopsided pair is often a bug.
    one_way: Vec<Trip>,
}

impl Arrow {
    const fn key(self) -> Key {
        match self {
            Self::Up => Key::ArrowUp,
            Self::Down => Key::ArrowDown,
            Self::Left => Key::ArrowLeft,
            Self::Right => Key::ArrowRight,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    const fn glyph(self) -> &'static str {
        match self {
            Self::Up => "↑",
            Self::Down => "↓",
            Self::Left => "←",
            Self::Right => "→",
        }
    }

    const fn side(self) -> &'static str {
        match self {
            Self::Up => "above",
            Self::Down => "below",
            Self::Left => "to the left",
            Self::Right => "to the right",
        }
    }

    const fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    const fn is_sideways(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

impl Tv {
    pub(super) fn new(services: Services) -> Self {
        Self::with_device(services, Arc::new(QuietTv))
    }

    fn with_device(services: Services, device: Arc<dyn Device>) -> Self {
        let host = Host { profile: Profile::tv(), device, player: None, fonts: FontFiles::embedded() };

        Self::on_host(services, host, SCREEN)
    }

    /// The app on another screen, such as a phone.
    pub(super) fn on(services: Services, profile: Profile, size: Vec2) -> Self {
        let host = Host { profile, device: Arc::new(QuietTv), player: None, fonts: FontFiles::embedded() };

        Self::on_host(services, host, size)
    }

    fn on_host(services: Services, host: Host, size: Vec2) -> Self {
        let locale = crate::i18n::lock_locale();

        let mut boot = Some((host, services));
        let running = Running { app: None, frame: eframe::Frame::_new_kittest() };

        let builder = Harness::builder().with_size(size);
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

        Self { harness, is_closed: false, _locale: locale }
    }

    /// One frame through the hook eframe runs before the app sees its input.
    pub(super) fn frame(&mut self) {
        let ctx = self.harness.ctx.clone();
        let mut input = std::mem::take(self.harness.input_mut());
        if let Some(app) = self.harness.state_mut().app.as_mut() {
            eframe::App::raw_input_hook(app, &ctx, &mut input);
        }

        *self.harness.input_mut() = input;
        self.harness.step();

        let viewports = self.harness.output().viewport_output.values();
        let mut commands = viewports.flat_map(|viewport| &viewport.commands);
        self.is_closed |= commands.any(|command| *command == ViewportCommand::Close);
    }

    /// Enough frames for focus to move in, a page to glide and the rail to open.
    pub(super) fn settle(&mut self) {
        for _ in 0..4 {
            self.frame();
        }
    }

    /// Frames until nothing asks for another, like a page still coasting to
    /// the focus: a coast moves at most `scroll`'s longest step a frame.
    fn settle_fully(&mut self) {
        for _ in 0..MOST_SETTLING_FRAMES {
            if !self.harness.ctx.has_requested_repaint() {
                return;
            }

            self.frame();
        }
    }

    pub(super) fn press(&mut self, key: Key) {
        for pressed in [true, false] {
            self.key_event(key, pressed, false);
        }

        self.settle();
    }

    /// The arrow held down: the first press, `repeats` auto-repeats a frame
    /// apart as a remote sends them, then the release.
    fn hold(&mut self, arrow: Arrow, repeats: usize) {
        for index in 0..=repeats {
            self.key_event(arrow.key(), true, index > 0);
            self.frame();
        }

        self.key_event(arrow.key(), false, false);
        self.settle();
    }

    fn key_event(&mut self, key: Key, pressed: bool, repeat: bool) {
        let modifiers = egui::Modifiers::NONE;
        let event = egui::Event::Key { key, physical_key: None, pressed, repeat, modifiers };
        self.harness.input_mut().events.push(event);
    }

    /// The remote's Back.
    pub(super) fn back(&mut self) {
        self.press(Key::BrowserBack);
    }

    /// A mouse, like an air remote's pointer, resting at `pos`.
    fn point_at(&mut self, pos: Pos2) {
        self.harness.input_mut().events.push(egui::Event::PointerMoved(pos));
        self.settle();
    }

    fn resize(&mut self, size: Vec2) {
        self.harness.set_size(size);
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

    pub(super) fn focused(&self) -> Option<Id> {
        self.harness.ctx.memory(egui::Memory::focused)
    }

    /// What a screen reader calls the stop with the focus. Empty without one.
    pub(super) fn focused_name(&self) -> String {
        self.focused().map(|id| self.name_of(id)).unwrap_or_default()
    }

    /// Presses the arrow until the D-pad is where it has to be. That may still have to load.
    pub(super) fn press_until(&mut self, arrow: Key, what: &str, is_there: impl Fn(&Self) -> bool) {
        let started_at = Instant::now();

        while !is_there(self) {
            let is_in_time = started_at.elapsed() < plugins::PATIENCE;
            assert!(is_in_time, "the D-pad does not reach {what}, but {}", self.focused_name());
            self.press(arrow);
        }
    }

    pub(super) fn press_to(&mut self, arrow: Key, name: &str) {
        self.press_until(arrow, name, |tv| tv.focused_name() == name);
    }

    fn focus_on(&mut self, id: Id) {
        focus::forget_shelf_stops(&self.harness.ctx);
        self.harness.ctx.memory_mut(|mem| mem.request_focus(id));
        self.settle();
    }

    pub(super) fn app(&mut self) -> &mut App {
        let app = self.harness.state_mut().app.as_mut();
        app.expect("the app boots on the first frame, before any test step")
    }

    /// The stops on screen now, named by what a screen reader would say.
    fn stops(&self) -> Vec<Stop> {
        let ctx = &self.harness.ctx;
        let placed = focus::placed(ctx);
        let mut labels = HashMap::new();
        for node in self.harness.root().children_recursive() {
            let node = node.accesskit_node();
            let label = node.label().unwrap_or_else(|| format!("{:?}", node.role()));
            labels.insert(node.locate().0, label);
        }

        let [field, _] = crate::widgets::search::stop_ids();
        let header = focus::group_of(ctx, field);
        let mut seen = HashMap::<String, usize>::new();
        let mut stops = Vec::with_capacity(placed.len());
        for stop in placed {
            let label = labels.get(&stop.id.accesskit_id()).cloned();
            let label = label.unwrap_or_else(|| String::from("(no label)"));
            let count = seen.entry(label.clone()).or_default();
            *count += 1;

            let name = if *count == 1 { label } else { format!("{label} #{count}") };
            let is_entry = focus::entry_of(ctx, stop.id) == Some(stop.id);
            let part = part_of(stop.id, &header);
            stops.push(Stop { id: stop.id, name, part, areas: stop.areas, is_entry });
        }

        stops
    }

    /// Where each stop is now and what each of their scroll areas shows.
    fn scene(&self, stops: &[Stop]) -> Scene {
        let ctx = &self.harness.ctx;
        let placed = focus::placed(ctx);
        let rect_of = |stop: &Stop| placed.iter().find(|seen| seen.id == stop.id).map(|seen| seen.rect);
        let rects = stops.iter().map(|stop| rect_of(stop).unwrap_or(Rect::NOTHING)).collect();

        let mut areas = HashMap::new();
        for area in stops.iter().flat_map(|stop| &stop.areas) {
            areas.entry(*area).or_insert_with(|| scroll::shape(ctx, *area));
        }

        Scene { rects, areas }
    }

    /// Where the first press lands, then every arrow from every stop, each
    /// from the stop as focus left it there.
    fn map(&mut self) -> Map {
        let stops = self.stops();

        self.press(Key::ArrowDown);
        let start = self.focused().and_then(|id| position(&stops, id));

        let mut presses = Vec::with_capacity(stops.len());
        for stop in &stops {
            presses.push(ARROWS.map(|arrow| self.press_from(stop, arrow, &stops)));
        }

        let one_way = self.one_way_trips(&stops, &presses);

        Map { start, stops, presses, one_way }
    }

    fn press_from(&mut self, stop: &Stop, arrow: Arrow, stops: &[Stop]) -> Press {
        self.focus_on(stop.id);
        assert_eq!(self.focused(), Some(stop.id), "{} cannot take the focus", stop.name);

        let scene = self.scene(stops);
        self.press(arrow.key());
        let landed = self.focused().filter(|&to| to != stop.id);

        Press { to: landed.and_then(|to| position(stops, to)), scene }
    }

    /// Every move of the map tried there and back, after the map is done, so
    /// that the extra presses cannot change it.
    fn one_way_trips(&mut self, stops: &[Stop], presses: &[[Press; 4]]) -> Vec<Trip> {
        let mut trips = Vec::new();
        for (from, row) in presses.iter().enumerate() {
            for (arrow, press) in ARROWS.into_iter().zip(row) {
                if press.to.is_none() {
                    continue;
                }

                self.focus_on(stops[from].id);
                self.press(arrow.key());
                let Some(there) = self.focused().and_then(|id| position(stops, id)) else { continue };

                if there == from {
                    continue;
                }

                self.press(arrow.opposite().key());
                let back = self.focused().and_then(|id| position(stops, id));
                if back != Some(from) {
                    trips.push(Trip { from, arrow, there, back });
                }
            }
        }

        trips
    }

    /// What is wrong with the focus now, if anything: it is gone, on something
    /// this frame did not build, or not wholly in view.
    pub(super) fn focus_problem(&self) -> Option<String> {
        let ctx = &self.harness.ctx;
        let Some(focused) = self.focused() else { return Some(String::from("nothing has the focus")) };

        let placed = focus::placed(ctx);
        let Some(stop) = placed.iter().find(|stop| stop.id == focused) else {
            return Some(format!("the focus is on {focused:?}, which is not a focus stop"));
        };

        let name = self.name_of(focused);
        // A TV lays out the same width in points at any size, so the screen in points is not the window's.
        let screen = ctx.content_rect().expand(EDGE_SLACK);
        if !screen.contains_rect(stop.rect) {
            return Some(format!("{name} has the focus off screen at {:?}", stop.rect));
        }

        for area in &stop.areas {
            let shape = scroll::shape(ctx, *area);
            if !shape.shows_all(stop.rect, EDGE_SLACK) {
                return Some(format!("{name} has the focus at {:?}, cut off by {:?}", stop.rect, shape.view));
            }
        }

        None
    }

    pub(super) fn name_of(&self, id: Id) -> String {
        let stops = self.stops();
        let stop = stops.into_iter().find(|stop| stop.id == id);

        stop.map_or_else(|| format!("{id:?}"), |stop| stop.name)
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

    /// One line a stop: `name  ↑ to  ↓ to  ← to  → to`, `·` where focus stays,
    /// then the moves the opposite arrow does not undo.
    fn render(&self) -> String {
        let width = self.stops.iter().map(|stop| stop.name.chars().count()).max().unwrap_or(0);
        let mut lines = vec![format!("start: {}", self.name(self.start)), String::new()];
        for (stop, presses) in self.stops.iter().zip(&self.presses) {
            let [up, down, left, right] = presses.each_ref().map(|press| self.name(press.to));
            let name = &stop.name;
            lines.push(format!("{name:<width$}  ↑ {up}  ↓ {down}  ← {left}  → {right}"));
        }

        if !self.one_way.is_empty() {
            lines.extend([String::new(), String::from("one way, the opposite arrow goes elsewhere:")]);
        }

        for trip in &self.one_way {
            let from = self.name(Some(trip.from));
            let (arrow, there) = (trip.arrow.glyph(), self.name(Some(trip.there)));
            let (opposite, back) = (trip.arrow.opposite().glyph(), self.name(trip.back));
            lines.push(format!("{from:<width$}  {arrow} {there}  {opposite} {back}"));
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

            queue.extend(self.presses[stop].iter().filter_map(|press| press.to));
        }

        seen
    }

    /// What breaks the rules every screen keeps, one line each.
    fn broken_rules(&self) -> Vec<String> {
        let mut broken = Vec::new();
        self.check_reach(&mut broken);
        self.check_moves(&mut broken);
        self.check_geometry(&mut broken);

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
        for (stop, presses) in self.stops.iter().zip(&self.presses) {
            for (arrow, press) in ARROWS.into_iter().zip(presses) {
                let Some(to) = press.to.map(|to| &self.stops[to]) else {
                    continue;
                };

                if let Some(rule) = rule_broken(stop.part, arrow.name(), to.part) {
                    broken.push(format!("{} {} → {}: {rule}", stop.name, arrow.name(), to.name));
                }

                let enters_rail = to.part == Part::Rail && stop.part != Part::Rail;
                if enters_rail && !to.is_entry {
                    let rule = "entering the side menu lands on its current item";
                    broken.push(format!("{} {} → {}: {rule}", stop.name, arrow.name(), to.name));
                }
            }
        }
    }

    /// Where each move lands, measured on the screen as it was when the arrow was pressed.
    fn check_geometry(&self, broken: &mut Vec<String>) {
        for (from, presses) in self.presses.iter().enumerate() {
            for (arrow, press) in ARROWS.into_iter().zip(presses) {
                let Some(to) = press.to else {
                    continue;
                };

                let jump = Jump { from, to, arrow, scene: &press.scene };
                let (start, end) = (self.name(Some(from)), self.name(Some(to)));
                let lines = self.jump_rules_broken(&jump).into_iter();
                broken.extend(lines.map(|rule| format!("{start} {} → {end}: {rule}", arrow.name())));
            }
        }
    }

    fn jump_rules_broken(&self, jump: &Jump<'_>) -> Vec<String> {
        let mut broken = Vec::new();
        let (from, to) = (jump.scene.rects[jump.from], jump.scene.rects[jump.to]);

        if !lies_toward(from, to, jump.arrow) {
            broken.push(format!("what it lands on is not {}", jump.arrow.side()));
        }

        if !self.is_in_view(jump.to, jump.from, jump.scene) {
            broken.push(String::from("what it lands on is out of view in its own list"));
        }

        if let Some(skipped) = self.skipped_beside(jump) {
            broken.push(format!("passes over {}", self.name(Some(skipped))));
        }

        if let Some(row) = self.skipped_row(jump) {
            broken.push(format!("passes over the row of {}", self.name(Some(row))));
        }

        broken
    }

    /// W3C spatial navigation takes only what is in view: `stop` is, from
    /// `from`, unless a scroll area `from` is not in hides it. An area both
    /// are in scrolls it into view on the way.
    fn is_in_view(&self, stop: usize, from: usize, scene: &Scene) -> bool {
        let rect = scene.rects[stop];
        let source = &self.stops[from].areas;
        let mut own = self.stops[stop].areas.iter().filter(|area| !source.contains(area));

        own.all(|area| scene.areas.get(area).is_some_and(|shape| shape.shows_part(rect)))
    }

    /// Left or Right past a stop in view, in line with the start and nearer
    /// than where it lands: `FocusFinder` takes such a stop first. Arriving
    /// in a group at its entry, the group's other members do not count.
    fn skipped_beside(&self, jump: &Jump<'_>) -> Option<usize> {
        if !jump.arrow.is_sideways() {
            return None;
        }

        let rects = &jump.scene.rects;
        let (from, to) = (rects[jump.from], rects[jump.to]);
        let lands_in_line = in_line(from, to, jump.arrow);
        let landed_at = gap(from, to, jump.arrow);

        let mut others = (0..self.stops.len()).filter(|&stop| stop != jump.from && stop != jump.to);
        others.find(|&stop| {
            let rect = rects[stop];
            let is_before = !lands_in_line || gap(from, rect, jump.arrow) < landed_at;
            let is_on_the_way = in_line(from, rect, jump.arrow) && lies_toward(from, rect, jump.arrow);
            let counts = is_on_the_way && !self.is_group_mate_of_entry(stop, jump);

            counts && is_before && self.is_in_view(stop, jump.from, jump.scene)
        })
    }

    /// `stop` is in the group `jump` enters from outside at its entry, as the
    /// side menu is entered at its current item rather than the nearest one.
    fn is_group_mate_of_entry(&self, stop: usize, jump: &Jump<'_>) -> bool {
        let landing = &self.stops[jump.to];
        if !landing.is_entry || self.stops[jump.from].part == landing.part {
            return false;
        }

        self.stops[stop].part == landing.part
    }

    /// Up or Down over a whole row of the page with a stop in view: the first
    /// such stop. A shelf's heading belongs to the shelf's row.
    fn skipped_row(&self, jump: &Jump<'_>) -> Option<usize> {
        if jump.arrow.is_sideways() || self.stops[jump.to].part != Part::Page {
            return None;
        }

        let rows = self.rows(jump.scene);
        let band = |stop: usize| {
            let row = rows.iter().find(|row| row.stops.contains(&stop));
            row.map_or(jump.scene.rects[stop].y_range(), |row| row.band)
        };

        let (from, to) = (band(jump.from), band(jump.to));
        let (above, below) = if jump.arrow == Arrow::Down { (from, to) } else { (to, from) };
        let gap = Rangef::new(above.max - EDGE_SLACK, below.min + EDGE_SLACK);
        let mut between = rows.iter().filter(|row| covers(gap, row.band));
        let in_view = |row: &Row| row.stops.iter().copied().find(|&stop| self.is_in_view(stop, jump.from, jump.scene));

        between.find_map(in_view)
    }

    /// The rows of the page: the stops of each shelf, with what sits within
    /// its band (its heading), and every other page stop on its own.
    fn rows(&self, scene: &Scene) -> Vec<Row> {
        let page = (0..self.stops.len()).filter(|&stop| self.stops[stop].part == Part::Page);
        let mut by_area = HashMap::<Id, Row>::new();
        let mut loose = Vec::new();
        for stop in page {
            let rect = scene.rects[stop];
            let Some(area) = self.shelf_of(stop, scene) else {
                loose.push(stop);
                continue;
            };

            let heading_top = scene.areas[&area].heading_top.unwrap_or(rect.top());
            let empty = Row { band: Rangef::new(heading_top, rect.bottom()), stops: Vec::new() };
            let row = by_area.entry(area).or_insert(empty);
            row.band = Rangef::new(row.band.min.min(rect.top()), row.band.max.max(rect.bottom()));
            row.stops.push(stop);
        }

        let mut bands = by_area.into_values().collect::<Vec<_>>();
        for stop in loose {
            let band = scene.rects[stop].y_range();
            let holder = bands.iter_mut().find(|row| covers(row.band.expand(EDGE_SLACK), band));
            if let Some(row) = holder {
                row.stops.push(stop);
                continue;
            }

            bands.push(Row { band, stops: vec![stop] });
        }

        bands
    }

    /// The scroll area of the shelf `stop` is on, if it is on one.
    fn shelf_of(&self, stop: usize, scene: &Scene) -> Option<Id> {
        let innermost = self.stops[stop].areas.last().copied()?;
        let shape = scene.areas.get(&innermost)?;

        (!shape.is_vertical).then_some(innermost)
    }
}

/// `FocusFinder.isCandidate`: both edges of `to` across the arrow lie further
/// that way than those of `from`.
fn lies_toward(from: Rect, to: Rect, arrow: Arrow) -> bool {
    match arrow {
        Arrow::Up => to.top() < from.top() && to.bottom() < from.bottom(),
        Arrow::Down => to.top() > from.top() && to.bottom() > from.bottom(),
        Arrow::Left => to.left() < from.left() && to.right() < from.right(),
        Arrow::Right => to.left() > from.left() && to.right() > from.right(),
    }
}

/// `FocusFinder.beamsOverlap`: `to` shares some of the band `from` sweeps along the arrow.
fn in_line(from: Rect, to: Rect, arrow: Arrow) -> bool {
    if arrow.is_sideways() {
        return to.bottom() > from.top() && to.top() < from.bottom();
    }

    to.right() > from.left() && to.left() < from.right()
}

/// `FocusFinder.majorAxisDistance`: how far past `from`'s edge `to` begins.
fn gap(from: Rect, to: Rect, arrow: Arrow) -> f32 {
    let gap = match arrow {
        Arrow::Up => from.top() - to.bottom(),
        Arrow::Down => to.top() - from.bottom(),
        Arrow::Left => from.left() - to.right(),
        Arrow::Right => to.left() - from.right(),
    };

    gap.max(0.0)
}

fn covers(outer: Rangef, inner: Rangef) -> bool {
    outer.min <= inner.min && inner.max <= outer.max
}

fn position(stops: &[Stop], id: Id) -> Option<usize> {
    stops.iter().position(|stop| stop.id == id)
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
