//! A desktop keyboard: an arrow switches to directional navigation, the same
//! the D-pad uses, and the mouse switches back.

use egui::{Context, CursorIcon, Event, Id, Key, Pos2, RawInput};

use super::{State, modal, with_state};
use crate::platform::{self, Navigation};

/// A pointer move shorter than this, in points, is the OS repeating where the mouse is.
const STILL_POINTER: f32 = 0.5;

/// Before egui sees the frame's input. `true` when an arrow switched to the
/// keys this frame: that press is taken, so it only shows where focus is.
pub(super) fn switch(ctx: &Context, raw_input: &mut RawInput) -> bool {
    let profile = platform::profile(ctx);
    if !profile.arrow_keys {
        return false;
    }

    if profile.is_directional() {
        leave_on_pointer(ctx, raw_input);
        return false;
    }

    enter_on_arrow(ctx, raw_input)
}

fn enter_on_arrow(ctx: &Context, raw_input: &mut RawInput) -> bool {
    // A field being typed in takes the arrows for its caret.
    if ctx.text_edit_focused() {
        return false;
    }

    let Some(index) = raw_input.events.iter().position(is_arrow_press) else { return false };

    raw_input.events.remove(index);
    // Nothing stays lit under a mouse that is no longer used.
    raw_input.events.push(Event::PointerGone);

    let pointer = ctx.input(|i| i.pointer.latest_pos());
    with_state(ctx, |state| state.pointer = pointer);
    platform::set_navigation(ctx, Navigation::Directional);

    true
}

fn leave_on_pointer(ctx: &Context, raw_input: &mut RawInput) {
    let still = with_state(ctx, |state| state.pointer);
    raw_input.events.retain(|event| !is_still(event, still));

    let is_used = raw_input.events.iter().any(is_pointer_use);
    if !is_used {
        return;
    }

    // egui forgot the pointer when the keys took over, and a wheel turn carries no position.
    if let Some(pos) = still {
        raw_input.events.insert(0, Event::PointerMoved(pos));
    }

    let typing = ctx.text_edit_focused();
    let parked = ctx.memory(egui::Memory::focused).filter(|_| !typing);
    if let Some(id) = parked {
        ctx.memory_mut(|mem| mem.surrender_focus(id));
    }

    with_state(ctx, |state| {
        let shelf_stops = std::mem::take(&mut state.shelf_stops);
        *state = State { shelf_stops, page_stop: state.page_stop, parked, ..State::default() };
    });
    platform::set_navigation(ctx, Navigation::Pointer);
}

/// The frame the keys took over: focus goes back where the mouse took it
/// from, else where the screen starts, unless the screen focused something itself.
pub(super) fn place(ctx: &Context, state: &State) {
    if ctx.memory(egui::Memory::focused).is_some() {
        return;
    }

    let is_built = |id: &Id| state.candidates.iter().any(|candidate| candidate.id == *id);
    let parked = state.parked.filter(is_built);
    let Some(target) = parked.or_else(|| modal::starting_point(ctx, state, state.content)) else { return };

    ctx.memory_mut(|mem| mem.request_focus(target));
    ctx.request_repaint();
}

/// While the keys drive the focus.
pub(super) fn hide_pointer(ctx: &Context) {
    if platform::profile(ctx).arrow_keys {
        ctx.set_cursor_icon(CursorIcon::None);
    }
}

fn is_arrow_press(event: &Event) -> bool {
    let Event::Key { key, pressed: true, modifiers, .. } = event else {
        return false;
    };

    let is_arrow = matches!(key, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight);

    is_arrow && modifiers.is_none()
}

fn is_still(event: &Event, still: Option<Pos2>) -> bool {
    let Event::PointerMoved(pos) = event else {
        return false;
    };

    still.is_some_and(|still| still.distance(*pos) < STILL_POINTER)
}

fn is_pointer_use(event: &Event) -> bool {
    matches!(
        event,
        Event::PointerMoved(_)
            | Event::PointerButton { pressed: true, .. }
            | Event::MouseWheel { .. }
            | Event::Touch { .. }
    )
}
