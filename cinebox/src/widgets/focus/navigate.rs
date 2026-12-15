//! Moving focus with the D-pad.
//!
//! egui moves focus on the arrows itself, but it also lands on widgets under an
//! open popup: it remembers focusable widgets from before the popup opened.
//! This walks only the current frame's focus stops on layers that take input,
//! scoring them the way egui does.

use egui::{Context, FocusDirection, Id, Rangef, Rect, Vec2, vec2};

use super::{Candidate, Group, Hold, State};

impl State {
    fn areas_of(&self, id: Id) -> &[Id] {
        let candidate = self.candidates.iter().find(|candidate| candidate.id == id);
        candidate.map_or(&[], |candidate| &candidate.areas)
    }

    fn group_mates(&self, id: Id) -> &[Id] {
        let group = self.groups.iter().find(|group| group.members.contains(&id));
        group.map_or(&[], |group| &group.members)
    }

    /// While a page glides to its top, what is on it counts where it will be:
    /// the focused widget can still be up under the bar it is moving away from.
    fn settled_candidates(&self, ctx: &Context) -> Vec<Candidate> {
        let settled = self.candidates.iter().map(|candidate| Candidate {
            rect: candidate.rect.translate(scroll::glide_left(ctx, &candidate.areas)),
            ..candidate.clone()
        });

        settled.collect()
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
}
use crate::platform::{self, Direction, UiSound};
use crate::widgets::scroll;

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
    if ctx.text_edit_focused() {
        return;
    }

    let Some(press) = ctx.input(|i| i.events.iter().find_map(arrow_press)) else {
        return;
    };

    let Some(focused) = ctx.memory(egui::Memory::focused) else {
        return;
    };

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

    let Some(nearest) = next_stop(ctx, state, focused, from.rect, press.direction) else {
        return;
    };

    let target = state.arrival(nearest, focused);
    if press.repeat && leaves_scrolling(state.areas_of(focused), state.areas_of(target)) {
        return;
    }

    ctx.memory_mut(|mem| mem.request_focus(target));
    let sound = UiSound::Navigate { direction: press.direction, repeat: press.repeat };
    platform::device(ctx).play_sound(sound);
}

/// The stop an arrow moves to from `focused`: the first rule that finds one wins.
fn next_stop(ctx: &Context, state: &State, focused: Id, from: Rect, direction: Direction) -> Option<Id> {
    let areas = state.areas_of(focused);
    let from = from.translate(scroll::glide_left(ctx, areas));
    let reachable = |target: &Candidate| !turns_into_another_row(target, from, areas, direction);
    let candidates = state.settled_candidates(ctx).into_iter().filter(reachable).collect::<Vec<_>>();

    let mates = state.group_mates(focused);
    if let Some(found) = nearest_in_group(ctx, from, direction, &candidates, mates) {
        return Some(found);
    }

    if let Some(found) = nearest_staying_in(ctx, from, direction, &candidates, areas) {
        return Some(found);
    }

    if let Some(found) = nearest_past(ctx, from, direction, &candidates) {
        return Some(found);
    }

    nearest_group_beside(ctx, from, direction, &candidates, &state.groups)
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

    nearest(ctx, from, toward(direction), along)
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
    let toward = toward(direction);
    for area in areas.iter().rev() {
        let inside = || candidates.iter().filter(|candidate| candidate.areas.contains(area));
        if let Some(found) = nearest(ctx, from, toward, inside()) {
            return Some(found);
        }

        if let Some(found) = nearest_past(ctx, from, direction, inside()) {
            return Some(found);
        }
    }

    nearest(ctx, from, toward, candidates)
}

/// The candidate closest to `from` within 45° of `toward`. Overlapping spans
/// count as aligned, so the list item below beats a button off to the side.
fn nearest<'a>(
    ctx: &Context,
    from: Rect,
    toward: Vec2,
    candidates: impl IntoIterator<Item = &'a Candidate>,
) -> Option<Id> {
    let mut best: Option<(Id, f32)> = None;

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

        let score = offset.length() / (alignment * alignment);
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
fn is_column(members: &[&Candidate]) -> bool {
    let Some(first) = members.first() else {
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
