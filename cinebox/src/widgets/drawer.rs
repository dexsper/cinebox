//! Right-hand overlay drawer (settings, torrent filters).

use egui::{Area, Frame, Id, Margin, Order, Rect, Sense, Ui, UiBuilder, pos2};

use crate::platform::{self, Compact};
use crate::theme::Theme;
use crate::widgets::{chrome, focus, intro};

const DRAWER_FRAC: f32 = 0.4;
const DRAWER_MIN: f32 = 340.0;
const DRAWER_MAX: f32 = 520.0;
/// Padding inside a phone's drawer, which has less height than width to give.
const COMPACT_PAD_X: f32 = 16.0;
const COMPACT_PAD_Y: f32 = 12.0;

#[derive(Clone, Debug, Default)]
pub(crate) struct Overlay {
    want_open: bool,
    anim_at: Option<f64>,
}

impl Overlay {
    #[must_use]
    pub(crate) fn is_open(&self) -> bool {
        self.want_open
    }

    #[must_use]
    pub(crate) fn animating(&self, now: f64) -> bool {
        intro::running(self.anim_at, now) && self.visual_t(now) > 0.0
    }

    pub(crate) fn toggle(&mut self, now: f64) {
        if self.want_open {
            self.begin_close(now);
            return;
        }

        self.begin_open(now);
    }

    pub(crate) fn begin_open(&mut self, now: f64) {
        let current = self.visual_t(now);
        self.want_open = true;
        self.anim_at = Some(intro::started_at(now, current));
    }

    pub(crate) fn begin_close(&mut self, now: f64) {
        let current = self.visual_t(now);
        self.want_open = false;
        self.anim_at = Some(intro::started_at(now, 1.0 - current));
    }

    pub(crate) fn snap_shut(&mut self) {
        self.want_open = false;
        self.anim_at = None;
    }

    /// Escape / chrome Back. `true` if the drawer consumed it.
    pub(crate) fn on_back(&mut self, now: f64) -> bool {
        if !self.is_blocking(now) {
            return false;
        }

        if !self.want_open {
            return true;
        }

        self.begin_close(now);
        true
    }

    #[must_use]
    pub(crate) fn is_blocking(&self, now: f64) -> bool {
        self.want_open || self.visual_t(now) > 0.02
    }

    #[must_use]
    pub(crate) fn visual_t(&self, now: f64) -> f32 {
        let t = intro::t(self.anim_at, now);
        if self.want_open {
            return t;
        }

        1.0 - t
    }

    fn finish_close(&mut self, now: f64) {
        if self.want_open {
            return;
        }

        if intro::running(self.anim_at, now) {
            return;
        }

        self.anim_at = None;
    }

    pub(crate) fn paint(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        id: &'static str,
        mut content: impl FnMut(&mut Ui, &Theme),
    ) {
        let now = ui.input(|i| i.time);
        self.finish_close(now);

        let t = self.visual_t(now);
        if t <= 0.001 {
            return;
        }

        if self.animating(now) {
            ui.ctx().request_repaint();
        }

        let full = ui.ctx().content_rect();
        let body_top = full.top() + chrome::bar_height(ui.ctx(), theme);
        let body = Rect::from_min_max(pos2(full.left(), body_top), full.right_bottom());
        let width = drawer_width(ui.ctx(), body.width());
        let shown = width * t;
        let drawer_left = body.right() - shown;
        let dim_rect = Rect::from_min_max(body.left_top(), pos2(drawer_left, body.bottom()));
        let drawer_rect = Rect::from_min_max(pos2(drawer_left, body.top()), body.right_bottom());
        let mut dim_clicked = false;

        Area::new(Id::new(id)).order(Order::Foreground).fixed_pos(body.min).constrain(false).show(ui.ctx(), |ui| {
            ui.set_min_size(body.size());
            ui.set_clip_rect(body);

            if self.want_open {
                focus::trap(ui);
            }

            if dim_rect.width() > 1.0 {
                ui.painter().rect_filled(dim_rect, 0.0, theme.overlay_at(t));
                // Not a focus stop: the D-pad belongs to the drawer.
                let dim = ui.interact(dim_rect, Id::new((id, "dim")), Sense::CLICK);
                if dim.clicked() {
                    dim_clicked = true;
                }
            }

            if drawer_rect.width() < 8.0 {
                return;
            }

            if platform::compact(ui.ctx()).is_some() {
                compact_panel(ui, theme, drawer_rect, &mut content);
                return;
            }

            // The background reaches the bottom; the content ends above the keyboard.
            ui.painter().rect_filled(drawer_rect, 0.0, theme.panel_elevated);
            let content_rect = above_keyboard(ui.ctx(), drawer_rect);
            ui.scope_builder(UiBuilder::new().max_rect(content_rect), |ui| {
                ui.set_min_size(content_rect.size());
                ui.set_max_size(content_rect.size());
                Frame::new().inner_margin(inner_margin(ui.ctx())).show(ui, |ui| {
                    content(ui, theme);
                });
            });
        });

        if dim_clicked {
            self.begin_close(now);
        }
    }
}

/// Upright, a phone has no room beside the drawer, so it takes the whole body
/// width; on its side it keeps the usual share without outgrowing the body.
fn drawer_width(ctx: &egui::Context, body_w: f32) -> f32 {
    let share = (body_w * DRAWER_FRAC).clamp(DRAWER_MIN, DRAWER_MAX);

    match platform::compact(ctx) {
        None => share,
        Some(Compact::Narrow) => body_w,
        Some(Compact::Short) => share.min(body_w),
    }
}

/// The panel on a phone. Its background reaches the screen's bottom, while
/// the content ends above the keyboard so a focused field scrolls into view;
/// the keyboard can cover more than an egui `Margin` holds, so the content
/// rect is cut instead.
fn compact_panel(ui: &mut Ui, theme: &Theme, rect: Rect, content: &mut impl FnMut(&mut Ui, &Theme)) {
    let ctx = ui.ctx().clone();
    let edge = platform::edge_inset(&ctx);
    let covered = platform::keyboard_inset(&ctx).max(edge.bottomf());
    let left = if rect.left() <= ctx.content_rect().left() { edge.leftf() } else { 0.0 };
    let min = pos2(rect.left() + left + COMPACT_PAD_X, rect.top() + COMPACT_PAD_Y);
    let max = pos2(rect.right() - edge.rightf() - COMPACT_PAD_X, rect.bottom() - covered - COMPACT_PAD_Y);
    let inner = Rect::from_min_max(min, max);

    ui.painter().rect_filled(rect, 0.0, theme.panel_elevated);
    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
        ui.set_min_size(inner.size());
        ui.set_max_size(inner.size());
        content(ui, theme);
    });
}

/// On a TV the keyboard rises over the drawer's bottom, so a focused field
/// scrolls into what it leaves.
fn above_keyboard(ctx: &egui::Context, rect: Rect) -> Rect {
    let bottom = rect.bottom() - platform::keyboard_inset(ctx);

    Rect::from_min_max(rect.min, pos2(rect.right(), bottom.max(rect.top())))
}

/// The drawer sits on the right edge, so its content keeps clear of it like the rest.
fn inner_margin(ctx: &egui::Context) -> Margin {
    let edge = platform::edge_inset(ctx);

    Margin { left: 20, right: 20 + edge.right, top: 16, bottom: 16 + edge.bottom }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_closed() {
        let overlay = Overlay::default();

        assert!(!overlay.is_open());
        assert!(!overlay.is_blocking(0.0));
        assert!((overlay.visual_t(0.0) - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn toggle_opens_and_closes() {
        let mut overlay = Overlay::default();

        overlay.toggle(1.0);
        assert!(overlay.is_open());
        assert!(overlay.on_back(1.1));
        assert!(!overlay.is_open());
    }
}
