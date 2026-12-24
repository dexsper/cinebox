//! Small anchored popup, the flyout analog of [`super::drawer`] (full-height)
//! and `egui::Modal` (centered). Used by the player's Settings, Playlist, and
//! Volume controls: video stays visible around it.

use egui::{Align2, Area, Frame, Id, Margin, Order, Pos2, Rect, Ui, pos2};

use crate::platform;
use crate::theme::{self, Theme};
use crate::widgets::{focus, scroll};

const ANCHOR_GAP: f32 = 10.0;
/// A popup keeps this far from the screen's edges.
const SCREEN_GAP: f32 = 8.0;

/// Default padding between the frame edge and the content.
pub(crate) const PAD: i8 = 10;

pub(crate) struct FlyoutOut {
    /// Painted popup rect (for hover checks).
    pub rect: Rect,

    /// A press landed outside both the popup and its anchor.
    pub dismissed: bool,
}

/// Which popup it is, what it hangs off, and how wide its content is.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placement {
    pub id: &'static str,
    pub anchor: Rect,
    pub width: f32,
}

/// Paint an anchored popup just above `anchor`, right edges aligned.
///
/// Dismissal on Escape is the caller's job (the player consumes Escape before
/// navigation does); this only reports outside presses.
pub(crate) fn show(
    ctx: &egui::Context,
    theme: &Theme,
    placement: Placement,
    content: impl FnOnce(&mut Ui, &Theme),
) -> FlyoutOut {
    let anchor = placement.anchor;
    let pos = pos2(anchor.right(), anchor.top() - ANCHOR_GAP);

    show_at(ctx, theme, placement, (Align2::RIGHT_BOTTOM, pos), content)
}

/// Paint an anchored popup just below `anchor`, left edges aligned.
pub(crate) fn show_below(
    ctx: &egui::Context,
    theme: &Theme,
    placement: Placement,
    content: impl FnOnce(&mut Ui, &Theme),
) -> FlyoutOut {
    let anchor = placement.anchor;
    let pos = pos2(anchor.left(), anchor.bottom() + ANCHOR_GAP);

    show_at(ctx, theme, placement, (Align2::LEFT_TOP, pos), content)
}

/// `pin` is the corner of the popup that sits on the point.
fn show_at(
    ctx: &egui::Context,
    theme: &Theme,
    placement: Placement,
    pin: (Align2, Pos2),
    content: impl FnOnce(&mut Ui, &Theme),
) -> FlyoutOut {
    let Placement { id, anchor, width } = placement;
    let (align, pos) = pin;
    let bounds = bounds(ctx);
    let is_compact = platform::compact(ctx).is_some();

    let response = Area::new(Id::new(id))
        .order(Order::Foreground)
        .pivot(align)
        .fixed_pos(pos)
        .constrain_to(bounds)
        .show(ctx, |ui| {
            focus::trap(ui);
            frame(theme, PAD).show(ui, |ui| {
                if !is_compact {
                    ui.set_width(width);
                    content(ui, theme);
                    return;
                }

                // A phone held sideways can be shorter than the popup, so its content scrolls.
                let frame_w = (f32::from(PAD) + theme::EDGE_W) * 2.0;
                ui.set_width(width.min(bounds.width() - frame_w));
                scroll::vertical_capped(ui, (id, "scroll"), bounds.height() - frame_w, |ui| content(ui, theme));
            });
        })
        .response;

    let rect = response.rect;
    let dismissed = pressed_outside(ctx, rect, anchor);

    FlyoutOut { rect, dismissed }
}

/// The raised, outlined panel of every popup over the page: flyouts, side
/// sheets, the phone's section menu, the setup wizard's card.
pub(crate) fn frame(theme: &Theme, margin: i8) -> Frame {
    Frame::new()
        .fill(theme.panel_elevated)
        .stroke(theme.edge())
        .corner_radius(theme.rounding(theme.radius_dialog))
        .inner_margin(Margin::same(margin))
}

/// Where a popup may sit: the screen with a margin, and on a phone also clear
/// of the system bars, the cutout and the keyboard.
pub(crate) fn bounds(ctx: &egui::Context) -> Rect {
    let screen = ctx.content_rect();
    if platform::compact(ctx).is_none() {
        return screen.shrink(SCREEN_GAP);
    }

    let edge = platform::edge_inset(ctx);
    let bottom = platform::keyboard_inset(ctx).max(edge.bottomf());
    let min = pos2(screen.left() + edge.leftf(), screen.top() + edge.topf());
    let max = pos2(screen.right() - edge.rightf(), screen.bottom() - bottom);

    Rect::from_min_max(min, max).shrink(SCREEN_GAP)
}

pub(crate) fn pressed_outside(ctx: &egui::Context, rect: Rect, anchor: Rect) -> bool {
    let pressed = ctx.input(|i| i.pointer.any_pressed());
    if !pressed {
        return false;
    }

    let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) else {
        return false;
    };

    !rect.contains(pos) && !anchor.contains(pos)
}
