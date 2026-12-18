//! Non-blocking toasts. Colors come from [`crate::theme::Theme`].

use egui::{Align2, Area, Color32, Frame, Id, Order, Sense, Vec2, vec2};

use crate::theme::{self, Theme};
use crate::widgets::text;

const HOLD_SECS: f64 = 4.0;
const FADE_SECS: f64 = 0.4;
/// Distance from the screen's edges, beyond what the system covers.
const EDGE_GAP: f32 = 16.0;
const MAX_W: f32 = 360.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToastKind {
    #[cfg_attr(not(test), expect(dead_code, reason = "no screen shows an info toast yet; the UI tests do"))]
    Info,

    #[cfg_attr(not(test), expect(dead_code, reason = "no screen shows a success toast yet; the UI tests do"))]
    Success,

    Error,
}

struct Toast {
    id: u64,
    kind: ToastKind,
    text: String,
    born: f64,
}

#[derive(Default)]
pub(crate) struct Toasts {
    items: Vec<Toast>,
    next_id: u64,
}

impl Toasts {
    #[cfg_attr(not(test), expect(dead_code, reason = "no screen shows an info toast yet; the UI tests do"))]
    pub(crate) fn info(&mut self, text: impl Into<String>, now: f64) {
        self.push(ToastKind::Info, text, now);
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "no screen shows a success toast yet; the UI tests do"))]
    pub(crate) fn success(&mut self, text: impl Into<String>, now: f64) {
        self.push(ToastKind::Success, text, now);
    }

    pub(crate) fn error(&mut self, text: impl Into<String>, now: f64) {
        self.push(ToastKind::Error, text, now);
    }

    /// A toast already showing the same text is renewed instead of stacked.
    fn push(&mut self, kind: ToastKind, text: impl Into<String>, now: f64) {
        let text = text.into();
        let showing = self.items.iter_mut().find(|toast| toast.text == text);
        if let Some(toast) = showing {
            toast.kind = kind;
            toast.born = now;
            return;
        }

        self.next_id = self.next_id.wrapping_add(1);
        self.items.push(Toast { id: self.next_id, kind, text, born: now });
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context, theme: &Theme) {
        let now = ctx.input(|i| i.time);
        self.items.retain(|toast| now - toast.born < HOLD_SECS);
        if self.items.is_empty() {
            return;
        }

        let gap = offset(ctx);
        let max_w = max_width(ctx);
        Area::new(Id::new("cinebox-toasts"))
            .anchor(Align2::RIGHT_BOTTOM, -gap)
            .order(Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_max_width(max_w);
                ui.spacing_mut().item_spacing.y = 8.0;
                let mut dismiss = None;
                for toast in self.items.iter().rev() {
                    let age = now - toast.born;
                    // Clamped to 1 until the last `FADE_SECS` of the hold, then down to 0.
                    let alpha = theme::fraction((HOLD_SECS - age) / FADE_SECS);

                    let accent = fade(kind_color(toast.kind, theme), alpha);
                    let bg = fade(theme.panel_elevated, alpha);
                    let fg = fade(theme.title, alpha);

                    let response = Frame::new()
                        .fill(bg)
                        .stroke(egui::Stroke::new(2.0, accent))
                        .corner_radius(theme.rounding(theme.radius_card))
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.label(text::plain(&toast.text, theme.text_body, fg));
                        })
                        .response;

                    let response = crate::widgets::button::pointing(response.interact(Sense::click()));
                    if response.clicked() {
                        dismiss = Some(toast.id);
                    }
                }

                if let Some(id) = dismiss {
                    self.items.retain(|toast| toast.id != id);
                }
            });

        if self.items.iter().any(|t| now - t.born > HOLD_SECS - FADE_SECS) {
            ctx.request_repaint();
        }
    }
}

/// From the bottom-right corner; on a phone also above the bottom bar and the keyboard.
fn offset(ctx: &egui::Context) -> Vec2 {
    let edge = crate::platform::edge_inset(ctx);
    let gap = Vec2::splat(EDGE_GAP) + edge.right_bottom();
    if crate::platform::compact(ctx).is_none() {
        return gap;
    }

    let bar = crate::widgets::compact_nav::bottom_cover(ctx);
    let covered = bar.max(crate::platform::keyboard_inset(ctx)).max(edge.bottomf());

    vec2(gap.x, EDGE_GAP + covered)
}

/// A phone's toasts stay inside the screen's width.
fn max_width(ctx: &egui::Context) -> f32 {
    if crate::platform::compact(ctx).is_none() {
        return MAX_W;
    }

    let edge = crate::platform::edge_inset(ctx);
    let room = ctx.content_rect().width() - edge.leftf() - edge.rightf() - EDGE_GAP * 2.0;

    MAX_W.min(room)
}

fn kind_color(kind: ToastKind, theme: &Theme) -> Color32 {
    match kind {
        ToastKind::Info => theme.toast_info,
        ToastKind::Success => theme.toast_ok,
        ToastKind::Error => theme.toast_err,
    }
}

fn fade(color: Color32, alpha: f32) -> Color32 {
    let [r, g, b, a] = color.to_array();
    Color32::from_rgba_unmultiplied(r, g, b, theme::round_u8(f32::from(a) * alpha))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_text_renews_instead_of_stacking() {
        let mut toasts = Toasts::default();

        toasts.error("Network failed", 1.0);
        toasts.error("Network failed", 2.0);

        assert_eq!(toasts.items.len(), 1);
        assert!((toasts.items[0].born - 2.0).abs() < f64::EPSILON);
    }
}
