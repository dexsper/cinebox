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
mod keyboard;
mod modal;
mod navigate;
mod ring;

use egui::{Context, EventFilter, Id, LayerId, PointerButton, Pos2, Rect, Response, Ui};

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
    /// Of a row of the menu beside the page: see [`beside_page`].
    reach: Option<Reach>,
}

/// How far up and down the page Right looks from a row of the menu beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// As far as an arrow does anywhere: 45 degrees.
    Cone,

    /// Only to what is level with the row. Up and Down never lead into the menu to it.
    Level,

    /// As [`Reach::Level`], and to the title bar while the page has nothing to stop at.
    LevelOrBar,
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
    /// A position in `candidates`, see [`prefer_next`].
    preferred_at: Option<usize>,
    holds: Vec<Hold>,
    groups: Vec<Group>,
    own_marks: Vec<Id>,
    /// Text fields being edited: the ring goes around the whole field, not its inner `TextEdit`.
    field_rings: Vec<(Id, Rect)>,
    /// A stop to refocus at the start of the next frame, the first it exists
    /// in: a field's once its typing ended, a screen's that Back returns to.
    return_to: Option<Id>,
    /// See [`FocusMark::behind_popup`].
    behind_popup: Option<Id>,
    /// The stop that held the focus until it left the screen, like a poster
    /// while Home reads its shelves again: it takes the focus back once it returns.
    vanished: Option<Id>,
    /// The screen last frame: a new size scrolls the focused widget into view again.
    screen: Option<Rect>,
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
    /// The stop focused last on each shelf, as `(shelf, stop)`, the latest last.
    shelf_stops: Vec<(Id, Id)>,
    /// The stop focused last on the page beside the menu.
    page_stop: Option<Id>,
    /// The stop the mouse took the focus from, for the keys to return to.
    parked: Option<Id>,
    /// Where the mouse was when the keys took over.
    pointer: Option<Pos2>,
    /// An arrow switched to the keys this frame, so focus is placed, not moved.
    is_placing: bool,
}

/// Where the focus was on a screen when another one opened over it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FocusMark {
    pub focused: Option<Id>,

    /// The stop that gets the focus once the popup that was open there closes.
    pub behind_popup: Option<Id>,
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
    shows_own_focus(response);
    lit(response)
}

/// A widget that shows focus its own way, so the shared ring is not added on top.
pub(crate) fn shows_own_focus(response: &Response) {
    let focused = response.has_focus() && directional(&response.ctx);
    if focused {
        with_state(&response.ctx, |state| state.own_marks.push(response.id));
    }
}

/// A title bar control, which lights up under the pointer: on a desktop the
/// keys light it the same way, since no OS title bar rings its controls. The
/// TV keeps the ring.
pub(crate) fn chrome_mark(response: &Response) {
    if platform::profile(&response.ctx).arrow_keys {
        shows_own_focus(response);
    }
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
        reach: None,
    };
    with_state(&response.ctx, |state| state.candidates.push(candidate));
}

/// The stop `id`, tracked this frame, is a row of the menu beside the page. The
/// D-pad takes it to sit at `rest`: where it is once focus leaves the menu,
/// which widens while focused. Right always enters the page from it: at the
/// nearest stop within `reach`, else at the one focused there last, else at the
/// first one.
pub(crate) fn beside_page(ctx: &Context, id: Id, rest: Rect, reach: Reach) {
    with_state(ctx, |state| {
        let candidate = state.candidates.iter_mut().find(|candidate| candidate.id == id);
        if let Some(candidate) = candidate {
            candidate.rect = rest;
            candidate.reach = Some(reach);
        }
    });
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

/// Scrolls the focused widget into view once more, after the page around it has moved or changed its size.
pub(crate) fn reveal_again(ctx: &Context) {
    with_state(ctx, |state| state.revealed = None);
}

/// The D-pad moves focus after the frame's widgets are built, so by the next
/// frame egui no longer reports it as `gained_focus`. While a list around the
/// widget is still scrolling, as under a held arrow, it waits for it to stop.
fn needs_reveal(response: &Response) -> bool {
    let ctx = &response.ctx;
    if !directional(ctx) {
        return response.gained_focus();
    }

    if !response.has_focus() {
        return false;
    }

    let id = response.id;
    let shown_before = with_state(ctx, |state| state.revealed);
    if shown_before == Some(id) {
        return false;
    }

    if !scroll::is_settled(ctx, &scroll::enclosing(ctx)) {
        ctx.request_repaint();
        return false;
    }

    with_state(ctx, |state| state.revealed = Some(id));

    true
}

/// Where the focus is now, for [`return_to`].
#[must_use]
pub(crate) fn mark(ctx: &Context) -> FocusMark {
    let focused = ctx.memory(egui::Memory::focused);
    let behind_popup = with_state(ctx, |state| state.modal.and(state.before_modal));

    FocusMark { focused, behind_popup }
}

/// Put the D-pad back where it was on a screen that is built from the next frame
/// on, like the poster a screen was opened from when Back returns to it.
pub(crate) fn return_to(ctx: &Context, mark: FocusMark) {
    if mark == FocusMark::default() {
        return;
    }

    if !directional(ctx) {
        if let Some(id) = mark.focused {
            ctx.memory_mut(|mem| mem.request_focus(id));
        }

        return;
    }

    // Focused now, the stop would be missing from this frame's accessibility tree.
    with_state(ctx, |state| {
        state.return_to = mark.focused;
        state.behind_popup = mark.behind_popup;
    });
    ctx.request_repaint();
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

/// [`prefer`] for the next stop to be built, whatever it is.
pub(crate) fn prefer_next(ctx: &Context) {
    if directional(ctx) {
        with_state(ctx, |state| state.preferred_at = Some(state.candidates.len()));
    }
}

/// Once the popup that is open now closes, the D-pad goes to this stop, even if it was built for the first time under
/// the popup.
pub(crate) fn return_behind_popup(response: &Response) {
    if directional(&response.ctx) {
        with_state(&response.ctx, |state| state.behind_popup = Some(response.id));
    }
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

/// Forget where the focus was on every shelf, so that a map's moves do not
/// depend on the order it tries them in.
#[cfg(test)]
pub(crate) fn forget_shelf_stops(ctx: &Context) {
    with_state(ctx, |state| state.shelf_stops.clear());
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
