//! The two per-frame hooks the app calls around building its UI.

use egui::{Context, Id, RawInput};

use super::{State, directional, keyboard, modal, navigate, ring, with_state};
use crate::theme::Theme;

/// Before egui sees the frame's input (`raw_input_hook`): settle where focus
/// should be, using what the previous frame registered.
pub(crate) fn begin_frame(ctx: &Context, raw_input: &mut RawInput) {
    let is_placing = keyboard::switch(ctx, raw_input);
    if !directional(ctx) {
        return;
    }

    let last = with_state(ctx, std::mem::take);
    let screen = ctx.content_rect();
    let is_resized = last.screen.is_some_and(|before| before != screen);
    let mut next = State {
        content: last.content,
        before_modal: last.before_modal,
        had_modal: last.had_modal,
        outer_focus: last.outer_focus.clone(),
        last_allowed: last.last_allowed,
        was_editing: ctx.text_edit_focused(),
        focused_before_input: ctx.memory(egui::Memory::focused),
        revealed: last.revealed.filter(|_| !is_resized),
        vanished: vanished_stop(ctx, &last),
        screen: Some(screen),
        shelf_stops: last.shelf_stops.clone(),
        page_stop: last.page_stop,
        parked: last.parked,
        pointer: last.pointer,
        is_placing,
        ..State::default()
    };

    if let Some(stop) = last.return_to {
        ctx.memory_mut(|mem| mem.request_focus(stop));
        // A page that still loads has no such stop yet: it counts as vanished until the page builds it.
        next.focused_before_input = Some(stop);
    }

    if let Some(stop) = next.vanished.filter(|stop| is_stop(&last, *stop)) {
        next.vanished = None;
        ctx.memory_mut(|mem| mem.request_focus(stop));
    }

    modal::keep_in_modal(ctx, &last, &mut next);

    if last.behind_popup.is_some() {
        next.before_modal = last.behind_popup;
    }

    modal::start_focus(ctx, &last, raw_input);

    with_state(ctx, |live| *live = next);
}

/// The stop egui dropped the focus from because the last frame did not build
/// it, kept for as long as nothing else takes the focus.
fn vanished_stop(ctx: &Context, last: &State) -> Option<Id> {
    if ctx.memory(egui::Memory::focused).is_some() {
        return None;
    }

    let Some(before) = last.focused_before_input else { return last.vanished };

    // Still built, it lost the focus some other way, like a click beside it.
    if is_stop(last, before) {
        return None;
    }

    Some(before)
}

fn is_stop(state: &State, id: Id) -> bool {
    state.candidates.iter().any(|candidate| candidate.id == id)
}

/// After every widget of the frame is shown.
pub(crate) fn end_frame(ctx: &Context, theme: &Theme) {
    if !directional(ctx) {
        return;
    }

    let state = with_state(ctx, |state| state.clone());
    if let Some((shelf, stop)) = navigate::focused_shelf_stop(ctx, &state) {
        with_state(ctx, |live| live.remember_shelf_stop(shelf, stop));
    }

    let page_stop = navigate::focused_page_stop(ctx, &state);
    if page_stop.is_some_and(|stop| state.page_stop != Some(stop)) {
        with_state(ctx, |live| live.page_stop = page_stop);
    }

    ring::paint(ctx, theme, &state);
    if state.is_placing {
        keyboard::place(ctx, &state);
    }

    navigate::step(ctx, &state);
    keyboard::hide_pointer(ctx);
}
