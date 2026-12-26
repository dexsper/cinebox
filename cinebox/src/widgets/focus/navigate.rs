//! Moving focus with the D-pad.
//!
//! egui moves focus on the arrows itself, but it also lands on widgets under an
//! open popup: it remembers focusable widgets from before the popup opened.
//! This walks only the current frame's focus stops on layers that take input,
//! scoring them the way egui does.

use egui::{Context, FocusDirection, Id, Rangef, Rect, Vec2, vec2};

use super::{Candidate, Group, Hold, Reach, State};

impl State {
    fn areas_of(&self, id: Id) -> &[Id] {
        let candidate = self.candidates.iter().find(|candidate| candidate.id == id);
        candidate.map_or(&[], |candidate| &candidate.areas)
    }

    /// Where the D-pad sees `id`, which [`super::beside_page`] may set apart from
    /// where it is drawn (`drawn`).
    fn rect_of(&self, id: Id, drawn: Rect) -> Rect {
        let candidate = self.candidates.iter().find(|candidate| candidate.id == id);
        candidate.map_or(drawn, |candidate| candidate.rect)
    }

    /// Of a row of the menu beside the page.
    fn reach_of(&self, id: Id) -> Option<Reach> {
        self.candidates.iter().find(|candidate| candidate.id == id)?.reach
    }

    /// Not in the title bar nor in the menu beside the page.
    fn is_on_page(&self, candidate: &Candidate) -> bool {
        self.content.is_some_and(|content| content.intersects(candidate.rect))
    }

    fn group_mates(&self, id: Id) -> &[Id] {
        let group = self.groups.iter().find(|group| group.members.contains(&id));
        group.map_or(&[], |group| &group.members)
    }

    fn arrival(&self, target: Id, from: Id) -> Id {
        let group = self.groups.iter().find(|group| group.members.contains(&target));
        let Some(group) = group else {
            return target;
        };

        if group.members.contains(&from) {
            return target;
        }

        group.entry
    }

    /// The horizontal list `id` sits in, if its innermost scroll area is one.
    fn shelf_of(&self, ctx: &Context, id: Id) -> Option<Id> {
        let area = *self.areas_of(id).last()?;
        let is_shelf = !scroll::shape(ctx, area).is_vertical;

        is_shelf.then_some(area)
    }

    pub(super) fn remember_shelf_stop(&mut self, area: Id, stop: Id) {
        if self.shelf_stops.last() == Some(&(area, stop)) {
            return;
        }

        self.shelf_stops.retain(|(seen, _)| *seen != area);
        if self.shelf_stops.len() >= REMEMBERED_SHELVES {
            self.shelf_stops.remove(0);
        }

        self.shelf_stops.push((area, stop));
    }

    /// Entering a shelf from outside it lands where the focus last left it, as
    /// Android's `focusRestorer` and tvOS's `remembersLastFocusedIndexPath` do,
    /// while that stop is still built and in view.
    fn restored(&self, ctx: &Context, target: Id, from: Id) -> Id {
        let Some(area) = self.shelf_of(ctx, target) else { return target };

        if self.areas_of(from).contains(&area) {
            return target;
        }

        let Some(&(_, kept)) = self.shelf_stops.iter().find(|(seen, _)| *seen == area) else { return target };

        let on_shelf = |candidate: &&Candidate| candidate.id == kept && candidate.areas.contains(&area);
        let Some(candidate) = self.candidates.iter().find(on_shelf) else { return target };

        if !is_shown(ctx, candidate, self.areas_of(from)) {
            return target;
        }

        kept
    }
}
use crate::platform::{self, Direction, UiSound};
use crate::widgets::scroll;

/// Layout rounding: edges this close count as touching.
const ROW_SLACK: f32 = 0.5;
/// Shelves whose last stop is kept: more than any screen holds.
const REMEMBERED_SHELVES: usize = 32;

struct ArrowPress {
    direction: Direction,
    repeat: bool,
}

impl Hold {
    fn keeps(&self, widget: Id, direction: Direction) -> bool {
        if self.id != widget {
            return false;
        }

        match direction {
            Direction::Left | Direction::Right => self.horizontal,
            Direction::Up | Direction::Down => self.vertical,
        }
    }
}

pub(super) fn step(ctx: &Context, state: &State) {
    let Some(press) = ctx.input(|i| i.events.iter().find_map(arrow_press)) else {
        return;
    };

    let Some(focused) = ctx.memory(egui::Memory::focused) else {
        return;
    };

    if ctx.text_edit_focused() {
        leave_field(ctx, state, focused, &press);
        return;
    }

    let held = state.holds.iter().any(|hold| hold.keeps(focused, press.direction));
    if held {
        return;
    }

    let Some(from) = ctx.read_response(focused) else {
        return;
    };

    // Cancels egui's own move for this press.
    ctx.memory_mut(|mem| mem.move_focus(FocusDirection::None));
    ctx.request_repaint();

    let Some(nearest) = next_stop(ctx, state, focused, state.rect_of(focused, from.rect), press.direction) else {
        return;
    };

    let target = state.restored(ctx, state.arrival(nearest, focused), focused);
    if press.repeat && leaves_scrolling(state.areas_of(focused), state.areas_of(target)) {
        return;
    }

    move_to(ctx, target, &press);
}

/// Up or Down while typing ends it and moves on from the field, as Android TV
/// asks: a one-line field has nowhere to take them. Left and Right stay with
/// the cursor.
fn leave_field(ctx: &Context, state: &State, edit: Id, press: &ArrowPress) {
    if matches!(press.direction, Direction::Left | Direction::Right) {
        return;
    }

    let Some((_, field)) = state.field_rings.iter().find(|(id, _)| *id == edit) else { return };

    let Some(nearest) = next_stop(ctx, state, edit, *field, press.direction) else { return };

    let target = state.restored(ctx, state.arrival(nearest, edit), edit);

    move_to(ctx, target, press);
}

/// The focused stop and the shelf it is on, for [`State::remember_shelf_stop`].
pub(super) fn focused_shelf_stop(ctx: &Context, state: &State) -> Option<(Id, Id)> {
    let focused = ctx.memory(egui::Memory::focused)?;
    let shelf = state.shelf_of(ctx, focused)?;

    Some((shelf, focused))
}

/// The focused stop, if it is on the page beside the menu.
pub(super) fn focused_page_stop(ctx: &Context, state: &State) -> Option<Id> {
    let focused = ctx.memory(egui::Memory::focused)?;
    let stop = state.candidates.iter().find(|candidate| candidate.id == focused)?;

    state.is_on_page(stop).then_some(focused)
}

fn move_to(ctx: &Context, target: Id, press: &ArrowPress) {
    ctx.memory_mut(|mem| mem.request_focus(target));
    let sound = UiSound::Navigate { direction: press.direction, repeat: press.repeat };
    platform::device(ctx).play_sound(sound);
}

/// The stop an arrow moves to from `focused`: the first rule that finds one wins.
fn next_stop(ctx: &Context, state: &State, focused: Id, from: Rect, direction: Direction) -> Option<Id> {
    let areas = state.areas_of(focused);
    let mates = state.group_mates(focused);
    let from = from.translate(scroll::glide_left(ctx, areas));

    if let Some(reach) = state.reach_of(focused).filter(|_| direction == Direction::Right) {
        return enter_page(ctx, state, from, reach);
    }

    let shown = state.candidates.iter().filter(|target| is_shown(ctx, target, areas));
    let settled = shown.map(|target| settle(ctx, target)).collect::<Vec<_>>();
    let leaves_in_line = leaves_only_in_line(&settled, mates, areas, direction);
    let reachable = |target: &&Candidate| {
        let is_outside = !mates.contains(&target.id) && !shares_area(&target.areas, areas);
        let is_off_line = leaves_in_line && is_outside && !in_line(from, target.rect, direction);

        !is_off_line && !turns_into_another_row(target, from, areas, direction)
    };
    let passes_menu = matches!(direction, Direction::Up | Direction::Down) && state.reach_of(focused).is_none();
    let ahead = settled.iter().filter(reachable).cloned();
    let (menu, ahead) = ahead.partition::<Vec<_>, _>(|target| passes_menu && target.reach.is_some());
    let candidates = within_next_row(ctx, focused, direction, ahead);

    if let Some(found) = nearest_in_group(ctx, from, direction, &candidates, mates) {
        return Some(found);
    }

    if let Some(found) = nearest_staying_in(ctx, from, direction, &candidates, areas) {
        return Some(found);
    }

    if let Some(found) = nearest_past(ctx, from, direction, &candidates) {
        return Some(found);
    }

    // Up or Down with nothing left that way on the page nor in the title bar.
    let own_rows = menu.iter().filter(|row| row.reach == Some(Reach::Cone));
    if let Some(found) = nearest_past(ctx, from, direction, own_rows) {
        return Some(found);
    }

    nearest_group_beside(ctx, from, direction, &settled, &state.groups)
}

/// Right from a row of the menu beside the page, whether the menu scrolls or
/// not. See [`super::beside_page`].
fn enter_page(ctx: &Context, state: &State, from: Rect, reach: Reach) -> Option<Id> {
    let shown = state.candidates.iter().filter(|target| is_shown(ctx, target, &[]));
    let settled = shown.map(|target| settle(ctx, target)).collect::<Vec<_>>();
    let is_open = |stop: &&Candidate| ctx.memory(|mem| mem.allows_interaction(stop.layer));
    let on_page = settled.iter().filter(|stop| state.is_on_page(stop)).filter(is_open).collect::<Vec<_>>();

    let Some(first) = on_page.first() else {
        // Nothing to enter yet. The title bar is within the cone, but not level with any row.
        let found = nearest_within(ctx, from, reach, settled.iter());
        if found.is_some() || reach != Reach::LevelOrBar {
            return found;
        }

        let bar = settled.iter().filter(|stop| stop.reach.is_none());
        return nearest_past(ctx, from, Direction::Up, bar);
    };

    let last = state.page_stop.filter(|last| on_page.iter().any(|stop| stop.id == *last));

    nearest_within(ctx, from, reach, on_page.iter().copied()).or(last).or(Some(first.id))
}

fn nearest_within<'a>(
    ctx: &Context,
    from: Rect,
    reach: Reach,
    candidates: impl Iterator<Item = &'a Candidate>,
) -> Option<Id> {
    match reach {
        Reach::Cone => nearest(ctx, from, Direction::Right, candidates),
        Reach::Level | Reach::LevelOrBar => first_level(from, candidates),
    }
}

/// The start of the row to the right that `from` is level with.
fn first_level<'a>(from: Rect, candidates: impl Iterator<Item = &'a Candidate>) -> Option<Id> {
    let beside = candidates.filter(|stop| stop.rect.left() >= from.right());
    let level = beside.filter(|stop| in_line(from, stop.rect, Direction::Right));
    let places = level.map(|stop| (span_offset(stop.rect.y_range(), from.y_range()).abs(), stop.rect.left(), stop.id));
    let first = places.min_by(|one, other| one.0.total_cmp(&other.0).then(one.1.total_cmp(&other.1)));

    first.map(|(_, _, id)| id)
}

/// While a page glides to its top, what is on it counts where it will be:
/// the focused widget can still be up under the bar it is moving away from.
fn settle(ctx: &Context, candidate: &Candidate) -> Candidate {
    let rect = candidate.rect.translate(scroll::glide_left(ctx, &candidate.areas));

    Candidate { rect, ..candidate.clone() }
}

/// W3C spatial navigation takes only what is in view: a stop scrolled out of
/// a list the focus is not in does not count. One in the focus's own list
/// does, since moving there scrolls it in.
fn is_shown(ctx: &Context, candidate: &Candidate, areas: &[Id]) -> bool {
    let mut own = candidate.areas.iter().filter(|area| !areas.contains(area));

    own.all(|area| scroll::shape(ctx, *area).shows_part(candidate.rect))
}

fn shares_area(a: &[Id], b: &[Id]) -> bool {
    a.iter().any(|area| b.contains(area))
}

/// Along its group (down the side menu, across the header) or sideways out
/// of its lists, the D-pad leaves only for a stop in line with it, as
/// `FocusFinder` keeps to the beam: a wide 45° cone reaches the search bar
/// from the end of a short shelf. The side menu beside a page is still
/// reached from anywhere along it, by [`nearest_group_beside`].
fn leaves_only_in_line(candidates: &[Candidate], mates: &[Id], areas: &[Id], direction: Direction) -> bool {
    let is_sideways = matches!(direction, Direction::Left | Direction::Right);
    if is_sideways && !areas.is_empty() {
        return true;
    }

    let group = candidates.iter().filter(|candidate| mates.contains(&candidate.id)).collect::<Vec<_>>();
    if group.is_empty() {
        return false;
    }

    is_column(&group) != is_sideways
}

/// `FocusFinder.beamsOverlap`: `to` shares some of the band `from` sweeps along the arrow.
fn in_line(from: Rect, to: Rect, direction: Direction) -> bool {
    match direction {
        Direction::Left | Direction::Right => to.bottom() > from.top() && to.top() < from.bottom(),
        Direction::Up | Direction::Down => to.right() > from.left() && to.left() < from.right(),
    }
}

/// Up or Down a page, the D-pad passes over no row: of the stops on the page
/// only those in its own row and in the next row that way count, so the end
/// of a short shelf is not skipped for a stop straight below it. A shelf's
/// row takes in its heading.
fn within_next_row(ctx: &Context, focused: Id, direction: Direction, candidates: Vec<Candidate>) -> Vec<Candidate> {
    if matches!(direction, Direction::Left | Direction::Right) {
        return candidates;
    }

    let Some(own) = candidates.iter().find(|candidate| candidate.id == focused) else { return candidates };

    let Some(page) = scroll::innermost_page(ctx, &own.areas) else { return candidates };

    let on_page = candidates.iter().filter(|candidate| candidate.areas.contains(&page));
    let bands = on_page.map(|candidate| (candidate.id, band(ctx, candidate))).collect::<Vec<_>>();
    let row_of = |id: Id| bands.iter().find(|(stop, _)| *stop == id).map(|(_, band)| row(*band, &bands));
    let Some(own_row) = row_of(focused) else { return candidates };

    let rows = bands.iter().map(|(_, band)| row(*band, &bands));
    let next_row = nearest_row(rows, own_row, direction);
    let counts = |candidate: &Candidate| {
        let Some(row) = row_of(candidate.id) else { return true };

        row == own_row || Some(row) == next_row
    };

    candidates.into_iter().filter(counts).collect()
}

/// The first of `rows` wholly past `own` that way.
fn nearest_row(rows: impl Iterator<Item = Rangef>, own: Rangef, direction: Direction) -> Option<Rangef> {
    match direction {
        Direction::Down => {
            let below = rows.filter(|row| row.min >= own.max - ROW_SLACK);
            below.min_by(|a, b| a.min.total_cmp(&b.min))
        }
        Direction::Up => {
            let above = rows.filter(|row| row.max <= own.min + ROW_SLACK);
            above.max_by(|a, b| a.max.total_cmp(&b.max))
        }
        Direction::Left | Direction::Right => None,
    }
}

/// How far down the page a stop reaches: on a shelf, from its heading to its bottom.
fn band(ctx: &Context, candidate: &Candidate) -> Rangef {
    let rect = candidate.rect;
    let Some(shelf) = candidate.areas.last() else { return rect.y_range() };

    let shape = scroll::shape(ctx, *shelf);
    let Some(heading_top) = shape.heading_top.filter(|_| !shape.is_vertical) else { return rect.y_range() };

    let heading_top = heading_top + scroll::glide_left(ctx, &candidate.areas).y;

    Rangef::new(heading_top.min(rect.top()), rect.bottom())
}

/// The widest of `bands` that takes in `band`, as a shelf's takes in its heading.
fn row(band: Rangef, bands: &[(Id, Rangef)]) -> Rangef {
    let covering = bands.iter().map(|(_, other)| *other).filter(|other| covers(other.expand(ROW_SLACK), band));

    covering.max_by(|a, b| a.span().total_cmp(&b.span())).unwrap_or(band)
}

fn covers(outer: Rangef, inner: Rangef) -> bool {
    outer.min <= inner.min && inner.max <= outer.max
}

fn arrow_press(event: &egui::Event) -> Option<ArrowPress> {
    let egui::Event::Key { key, pressed: true, repeat, .. } = event else {
        return None;
    };

    #[expect(clippy::wildcard_enum_match_arm, reason = "only arrows move focus")]
    let direction = match key {
        egui::Key::ArrowUp => Direction::Up,
        egui::Key::ArrowDown => Direction::Down,
        egui::Key::ArrowLeft => Direction::Left,
        egui::Key::ArrowRight => Direction::Right,
        _ => return None,
    };

    Some(ArrowPress { direction, repeat: *repeat })
}

/// Sideways out of a shelf, the D-pad does not turn the corner into another
/// row of the same page: past a shelf's end it stays, and from its start it
/// still reaches what is beside the page, like the side menu.
fn turns_into_another_row(candidate: &Candidate, from: Rect, areas: &[Id], direction: Direction) -> bool {
    if matches!(direction, Direction::Up | Direction::Down) {
        return false;
    }

    let Some(shelf) = areas.last() else {
        return false;
    };

    if candidate.areas.contains(shelf) {
        return false;
    }

    let same_page = areas.iter().any(|area| candidate.areas.contains(area));
    if !same_page {
        return false;
    }

    span_offset(candidate.rect.y_range(), from.y_range()) != 0.0
}

/// Sideways along a group, like the header, the D-pad goes on to the next
/// member: a widget below the bar can be nearer on screen, like the Filters
/// button under settings on the torrents page.
fn nearest_in_group(
    ctx: &Context,
    from: Rect,
    direction: Direction,
    candidates: &[Candidate],
    mates: &[Id],
) -> Option<Id> {
    if matches!(direction, Direction::Up | Direction::Down) {
        return None;
    }

    let along = candidates.iter().filter(|candidate| mates.contains(&candidate.id));

    nearest(ctx, from, direction, along)
}

/// A held arrow scrolls: it stops at the edge of the lists the focus is in
/// rather than running out into a bar or menu beside them. A new press leaves.
fn leaves_scrolling(from: &[Id], to: &[Id]) -> bool {
    if from.is_empty() {
        return false;
    }

    !from.iter().any(|area| to.contains(area))
}

fn toward(direction: Direction) -> Vec2 {
    match direction {
        Direction::Up => Vec2::UP,
        Direction::Down => Vec2::DOWN,
        Direction::Left => Vec2::LEFT,
        Direction::Right => Vec2::RIGHT,
    }
}

/// Inside a scroll area the D-pad stays in it while the area has somewhere
/// to go that way, even when a widget outside (a side menu, the search bar)
/// is nearer on screen: scrolling brings the next item into view. Only then
/// does it leave, one enclosing area at a time.
///
/// Up or Down counts anything wholly above (below) in the area, not just the
/// cone: far along a long shelf, the shorter shelf above ends well to the left.
fn nearest_staying_in(
    ctx: &Context,
    from: Rect,
    direction: Direction,
    candidates: &[Candidate],
    areas: &[Id],
) -> Option<Id> {
    for area in areas.iter().rev() {
        let inside = || candidates.iter().filter(|candidate| candidate.areas.contains(area));
        if let Some(found) = nearest(ctx, from, direction, inside()) {
            return Some(found);
        }

        if let Some(found) = nearest_past(ctx, from, direction, inside()) {
            return Some(found);
        }
    }

    nearest(ctx, from, direction, candidates)
}

/// The candidate closest to `from` within 45° of `direction`. Overlapping
/// spans count as aligned, so the list item below beats a button off to the
/// side. Sideways, one in line beats any that is not (`FocusFinder.beamBeats`):
/// from the side menu, a poster level with the item beats a heading above.
fn nearest<'a>(
    ctx: &Context,
    from: Rect,
    direction: Direction,
    candidates: impl IntoIterator<Item = &'a Candidate>,
) -> Option<Id> {
    let toward = toward(direction);
    let is_sideways = matches!(direction, Direction::Left | Direction::Right);
    let mut best: Option<(Id, (bool, f32))> = None;

    for candidate in candidates {
        let interactive = ctx.memory(|mem| mem.allows_interaction(candidate.layer));
        if !interactive {
            continue;
        }

        let dx = span_offset(candidate.rect.x_range(), from.x_range());
        let dy = span_offset(candidate.rect.y_range(), from.y_range());
        let offset = vec2(dx, dy);

        // Zero for anything overlapping `from`, the focused widget included.
        let alignment = offset.normalized().dot(toward);
        if alignment < std::f32::consts::FRAC_1_SQRT_2 {
            continue;
        }

        let is_off_beam = is_sideways && !in_line(from, candidate.rect, direction);
        let score = (is_off_beam, offset.length() / (alignment * alignment));
        let better = best.is_none_or(|(_, best_score)| score < best_score);
        if better {
            best = Some((candidate.id, score));
        }
    }

    best.map(|(id, _)| id)
}

/// Up or Down with nothing inside the cone: the closest stop wholly above (below).
/// Reaches a top bar from anywhere under it, however far to the side.
fn nearest_past<'a>(
    ctx: &Context,
    from: Rect,
    direction: Direction,
    candidates: impl IntoIterator<Item = &'a Candidate>,
) -> Option<Id> {
    let mut best: Option<(Id, f32)> = None;

    for candidate in candidates {
        let interactive = ctx.memory(|mem| mem.allows_interaction(candidate.layer));
        if !interactive {
            continue;
        }

        let gap = match direction {
            Direction::Up => from.top() - candidate.rect.bottom(),
            Direction::Down => candidate.rect.top() - from.bottom(),
            Direction::Left | Direction::Right => return None,
        };
        if gap < 0.0 {
            continue;
        }

        let dx = span_offset(candidate.rect.x_range(), from.x_range());
        let score = vec2(dx, gap).length();
        let better = best.is_none_or(|(_, best_score)| score < best_score);
        if better {
            best = Some((candidate.id, score));
        }
    }

    best.map(|(id, _)| id)
}

/// Stops one above another, like the side menu, not side by side like the header.
/// A lone one is no column: the header may have nothing but the search field.
fn is_column(members: &[&Candidate]) -> bool {
    let [first, _, ..] = members else {
        return false;
    };

    let column = first.rect.x_range();
    members.iter().all(|member| span_offset(member.rect.x_range(), column) == 0.0)
}

/// Left or Right with nothing inside the cone: the closest member of a column
/// group lying wholly to that side, like the side menu. Reaches it from far
/// down a long page, well below its last item. A row, like the header, is not
/// beside anything: past a short shelf's end the D-pad stays.
fn nearest_group_beside(
    ctx: &Context,
    from: Rect,
    direction: Direction,
    candidates: &[Candidate],
    groups: &[Group],
) -> Option<Id> {
    let mut best: Option<(Id, f32)> = None;

    for group in groups {
        let members = candidates.iter().filter(|candidate| group.members.contains(&candidate.id));
        let shown = members.filter(|member| ctx.memory(|mem| mem.allows_interaction(member.layer)));
        let shown = shown.collect::<Vec<_>>();
        if !is_column(&shown) {
            continue;
        }

        let Some(span) = shown.iter().map(|member| member.rect).reduce(Rect::union) else {
            continue;
        };

        let gap = match direction {
            Direction::Left => from.left() - span.right(),
            Direction::Right => span.left() - from.right(),
            Direction::Up | Direction::Down => return None,
        };
        if gap < 0.0 {
            continue;
        }

        for member in shown {
            let dy = span_offset(member.rect.y_range(), from.y_range());
            let score = vec2(gap, dy).length();
            let better = best.is_none_or(|(_, best_score)| score < best_score);
            if better {
                best = Some((member.id, score));
            }
        }
    }

    best.map(|(id, _)| id)
}

/// Zero when the spans overlap by at least half the shorter one, else the
/// distance between their centers (negative when `a` comes first).
fn span_offset(a: Rangef, b: Rangef) -> f32 {
    let overlap = a.intersection(b).span();
    let shorter = a.span().min(b.span());
    if overlap >= shorter * 0.5 {
        return 0.0;
    }

    a.center() - b.center()
}
