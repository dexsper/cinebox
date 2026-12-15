//! Directional (D-pad) focus.
//!
//! egui clicks the focused widget on Enter; this adds what a remote needs on
//! top: moving focus with the arrows between the widgets passed to [`track`],
//! a visible ring, scrolling the focused widget into view, a starting point
//! when nothing is focused, keeping focus inside popups, and text fields that
//! do not swallow the D-pad. With pointer navigation everything here is inert
//! except the scroll in [`track`].

mod edit_gate;
mod frame;
mod modal;
mod navigate;
mod ring;

use egui::{Context, EventFilter, Id, LayerId, PointerButton, Rect, Response, Ui};

use crate::platform::{self, UiSound};
use crate::widgets::scroll;

pub(crate) use edit_gate::{edit_done, edit_gate, field_stop};
pub(crate) use frame::{begin_frame, end_frame};

/// A focusable widget seen this frame, in creation (reading) order.
#[derive(Clone)]
struct Candidate {
    id: Id,
    rect: Rect,
    layer: LayerId,
    /// The scroll areas it sits in, outermost first.
    areas: Vec<Id>,
}

/// A widget that takes some arrows itself while focused (see [`hold_arrows`]).
#[derive(Clone, Copy)]
struct Hold {
    id: Id,
    horizontal: bool,
    vertical: bool,
}

/// See [`group`].
#[derive(Clone)]
struct Group {
    members: Vec<Id>,
    entry: Id,
}

#[derive(Clone, Default)]
struct State {
    /// Filled while the frame is built; [`begin_frame`] keeps last frame's for its decisions.
    candidates: Vec<Candidate>,
    preferred: Option<Id>,
    holds: Vec<Hold>,
    groups: Vec<Group>,
    own_marks: Vec<Id>,
    /// Text fields being edited: the ring goes around the whole field, not its inner `TextEdit`.
    field_rings: Vec<(Id, Rect)>,
    /// A field's stop to refocus once its typing ended; the stop only exists
    /// from the next frame on.
    return_to: Option<Id>,
    content: Option<Rect>,
    before_modal: Option<Id>,
    had_modal: bool,
    /// The top modal layer last frame.
    modal: Option<LayerId>,
    /// Where focus was in each modal layer a popup opened over, outermost first.
    outer_focus: Vec<(LayerId, Id)>,
    last_allowed: Option<Id>,
    was_editing: bool,
    focused_before_input: Option<Id>,
    /// The focused widget last scrolled into view.
    revealed: Option<Id>,
}

fn state_id() -> Id {
    Id::new("cinebox-focus")
}

fn with_state<R>(ctx: &Context, f: impl FnOnce(&mut State) -> R) -> R {
    ctx.data_mut(|data| f(data.get_temp_mut_or_default::<State>(state_id())))
}

fn directional(ctx: &Context) -> bool {
    platform::profile(ctx).is_directional()
}

/// Pointer over the widget, or the D-pad on it: when a widget that paints its
/// own background shows the hover look. The focus ring is painted on top.
#[must_use]
pub(crate) fn lit(response: &Response) -> bool {
    let focused = response.has_focus() && directional(&response.ctx);
    focused || response.hovered()
}

/// Like [`lit`], for a widget that shows focus its own way (a poster's ring,
/// a side menu item's fill), so the shared ring is not added on top.
#[must_use]
pub(crate) fn own_mark(response: &Response) -> bool {
    let focused = response.has_focus() && directional(&response.ctx);
    if focused {
        with_state(&response.ctx, |state| state.own_marks.push(response.id));
        return true;
    }

    response.hovered()
}

/// Register a clickable as a focus stop. Must run where the widget is created
/// (inside its scroll area), so gaining focus can scroll it into view.
pub(crate) fn track(response: &Response) {
    if needs_reveal(response) {
        reveal(response);
    }

    if !directional(&response.ctx) {
        return;
    }

    let focusable = response.sense.is_focusable() && response.enabled();
    if !focusable {
        return;
    }

    let by_remote = response.clicked() && !response.clicked_by(PointerButton::Primary);
    if by_remote {
        platform::device(&response.ctx).play_sound(UiSound::Activate);
    }

    let candidate = Candidate {
        id: response.id,
        rect: response.rect,
        layer: response.layer_id,
        areas: scroll::enclosing(&response.ctx),
    };
    with_state(&response.ctx, |state| state.candidates.push(candidate));
}

/// The first row of a page also brings back what sits above it there (a title,
/// a poster), which has no stop of its own to reach it by.
fn reveal(response: &Response) {
    let Some(page) = first_row_of(response) else {
        scroll::reveal(response);
        return;
    };

    scroll::reveal_page_top(response, page);
}

/// The page `response` is on, if no stop on that page lies above it.
fn first_row_of(response: &Response) -> Option<Id> {
    let ctx = &response.ctx;
    if !directional(ctx) {
        return None;
    }

    let page = scroll::innermost_page(ctx, &scroll::enclosing(ctx))?;
    // Stops above it were built earlier this frame.
    let stop_above = with_state(ctx, |state| {
        let mut on_page = state.candidates.iter().filter(|stop| stop.areas.contains(&page));
        on_page.any(|stop| stop.rect.bottom() <= response.rect.top())
    });
    if stop_above {
        return None;
    }

    scroll::can_show_top(ctx, page, response.rect).then_some(page)
}

/// The D-pad moves focus after the frame's widgets are built, so by the next
/// frame egui no longer reports it as `gained_focus`.
fn needs_reveal(response: &Response) -> bool {
    if !directional(&response.ctx) {
        return response.gained_focus();
    }

    if !response.has_focus() {
        return false;
    }

    let id = response.id;
    let shown_before = with_state(&response.ctx, |state| state.revealed.replace(id));

    shown_before != Some(id)
}

/// Keep the D-pad inside this popup while it is open.
pub(crate) fn trap(ui: &Ui) {
    if !directional(ui.ctx()) {
        return;
    }

    let layer = ui.layer_id();
    ui.ctx().memory_mut(|mem| mem.set_modal_layer(layer));

    // Focus moves in at the start of the next frame, so there has to be one.
    if focused_layer(ui.ctx()) != Some(layer) {
        ui.ctx().request_repaint();
    }
}

/// Put the D-pad on this item of a popup that just opened.
pub(crate) fn enter_popup(response: &Response) {
    if directional(&response.ctx) {
        response.request_focus();
    }
}

/// Where focus should start in this popup or screen instead of its first widget
/// (the current choice, the main action). The first call in a frame wins.
pub(crate) fn prefer(response: &Response) {
    if !directional(&response.ctx) {
        return;
    }

    let id = response.id;
    with_state(&response.ctx, |state| {
        state.preferred.get_or_insert(id);
    });
}

/// Stops entered as one, like a side menu: arriving from outside lands on
/// `entry` (the current choice) rather than on whichever member is nearest.
pub(crate) fn group(ctx: &Context, members: Vec<Id>, entry: Id) {
    if !directional(ctx) {
        return;
    }

    with_state(ctx, |state| state.groups.push(Group { members, entry }));
}

/// The arrows act on this widget instead of moving focus off it (seek bars, video).
pub(crate) fn hold_arrows(ui: &Ui, id: Id, horizontal: bool, vertical: bool) {
    let filter = EventFilter { horizontal_arrows: horizontal, vertical_arrows: vertical, ..EventFilter::default() };

    ui.ctx().memory_mut(|mem| mem.set_focus_lock_filter(id, filter));

    let hold = Hold { id, horizontal, vertical };
    with_state(ui.ctx(), |state| state.holds.push(hold));
}

/// A popup was open last frame. Once it closes, focus goes back to what
/// opened it at the start of the next frame, so nothing should take the
/// focus it left empty in the meantime.
#[must_use]
pub(crate) fn popup_was_open(ctx: &Context) -> bool {
    with_state(ctx, |state| state.had_modal)
}

/// The focused widget's layer, from the previous frame.
#[must_use]
pub(crate) fn focused_layer(ctx: &Context) -> Option<LayerId> {
    let id = ctx.memory(egui::Memory::focused)?;

    ctx.read_response(id).map(|response| response.layer_id)
}

/// Where the starting focus should land: the screen body, not the title bar or rail.
pub(crate) fn set_content(ctx: &Context, rect: Rect) {
    with_state(ctx, |state| state.content = Some(rect));
}

/// A text field was focused when this frame's input arrived, so Escape (the
/// remote's Back) only leaves the field.
#[must_use]
pub(crate) fn was_editing(ctx: &Context) -> bool {
    with_state(ctx, |state| state.was_editing)
}

/// A focus stop of the last frame, where the D-pad saw it.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub(crate) id: Id,
    pub(crate) rect: Rect,
    /// The scroll areas it sits in, outermost first, as [`scroll::shape`] knows them.
    pub(crate) areas: Vec<Id>,
}

/// Every focus stop of the last frame, in reading order.
#[cfg(test)]
#[must_use]
pub(crate) fn stops(ctx: &Context) -> Vec<Id> {
    with_state(ctx, |state| state.candidates.iter().map(|candidate| candidate.id).collect())
}

/// Every focus stop of the last frame with its place, in reading order.
#[cfg(test)]
#[must_use]
pub(crate) fn placed(ctx: &Context) -> Vec<Placed> {
    let place = |seen: &Candidate| Placed { id: seen.id, rect: seen.rect, areas: seen.areas.clone() };

    with_state(ctx, |state| state.candidates.iter().map(place).collect())
}

/// The members of the last frame's group that `member` is in, none if it is in none.
#[cfg(test)]
#[must_use]
pub(crate) fn group_of(ctx: &Context, member: Id) -> Vec<Id> {
    with_state(ctx, |state| {
        let group = state.groups.iter().find(|group| group.members.contains(&member));
        group.map(|group| group.members.clone()).unwrap_or_default()
    })
}

/// Where arriving from outside the last frame's group of `member` lands, if it is in one.
#[cfg(test)]
#[must_use]
pub(crate) fn entry_of(ctx: &Context, member: Id) -> Option<Id> {
    with_state(ctx, |state| {
        let group = state.groups.iter().find(|group| group.members.contains(&member));
        group.map(|group| group.entry)
    })
}

/// The widget focused when this frame's input arrived. egui drops the focus
/// on Escape (the remote's Back) before the app sees the key.
#[must_use]
pub(crate) fn focused_before_input(ctx: &Context) -> Option<Id> {
    with_state(ctx, |state| state.focused_before_input)
}
