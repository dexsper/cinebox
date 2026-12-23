//! The desktop's floating window: the video alone, with a few buttons over it
//! while the pointer moves. Dragging it moves the window.

use cinebox_player::SEEK_SECS;
use egui::{Align, Area, Id, Layout, Order, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use egui_material_icons::icons::{ICON_FORWARD_10, ICON_OPEN_IN_FULL, ICON_PAUSE, ICON_PLAY_ARROW, ICON_REPLAY_10};
use rust_i18n::t;

use super::overlay::{BTN, BTN_GAP, BtnLook, icon_btn};
use crate::theme::Theme;
use crate::widgets::chrome;

/// How much of the badge scrim darkens the video under the buttons.
const DIM: f32 = 0.6;
/// Between the back button and the window's corner.
const CORNER_INSET: f32 = 8.0;

/// What the floating window's controls need to render.
#[derive(Debug, Clone, Copy)]
pub(super) struct FloatingView {
    pub video: Rect,
    pub is_live: bool,
    pub is_paused: bool,
    pub alpha: f32,
}

/// What one frame of the floating window asks for.
#[derive(Debug, Default)]
pub(super) struct FloatingOut {
    pub is_pause_toggled: bool,
    pub seek_rel: Option<f64>,
    /// Back to the app's window: the button or a double click.
    pub is_back_clicked: bool,
}

pub(super) fn controls(ui: &Ui, theme: &Theme, view: &FloatingView) -> FloatingOut {
    let FloatingView { video, alpha, .. } = *view;
    let drag = ui.interact(video, Id::new("player-floating-drag"), Sense::click_and_drag());
    if drag.drag_started() {
        chrome::drag_window(ui.ctx());
    }

    let mut out = FloatingOut { is_back_clicked: drag.double_clicked(), ..FloatingOut::default() };
    if alpha <= 0.01 {
        return out;
    }

    let area = Area::new(Id::new("player-floating")).order(Order::Foreground).fixed_pos(video.min).constrain(false);
    area.show(ui.ctx(), |ui| {
        ui.set_opacity(alpha);
        ui.painter().rect_filled(video, 0.0, theme.badge_bg.gamma_multiply(DIM));

        let pressed = transport(ui, theme, view);
        let is_back_pressed = back(ui, theme, video);
        out = FloatingOut { is_back_clicked: out.is_back_clicked || is_back_pressed, ..pressed };
    });

    out
}

fn transport(ui: &mut Ui, theme: &Theme, view: &FloatingView) -> FloatingOut {
    let mut out = FloatingOut::default();
    let buttons = 3.0 * BTN;
    let gaps = 2.0 * BTN_GAP;

    let row = Rect::from_center_size(view.video.center(), vec2(buttons + gaps, BTN));
    let mut center = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)));

    center.spacing_mut().item_spacing.x = BTN_GAP;
    let look = BtnLook { size: Vec2::splat(BTN), is_enabled: true, is_active: false };

    if view.is_live {
        center.allocate_space(look.size);
    } else if icon_btn(&mut center, theme, ICON_REPLAY_10, "−10s", look).clicked() {
        out.seek_rel = Some(-SEEK_SECS);
    }

    let icon = if view.is_paused { ICON_PLAY_ARROW } else { ICON_PAUSE };
    let hint = if view.is_paused { t!("player.play") } else { t!("player.pause") };
    out.is_pause_toggled = icon_btn(&mut center, theme, icon, hint.as_ref(), look).clicked();

    if view.is_live {
        center.allocate_space(look.size);
    } else if icon_btn(&mut center, theme, ICON_FORWARD_10, "+10s", look).clicked() {
        out.seek_rel = Some(SEEK_SECS);
    }

    out
}

/// The top right corner's button, back to the app's window.
fn back(ui: &mut Ui, theme: &Theme, video: Rect) -> bool {
    let corner = video.shrink(CORNER_INSET).right_top();
    let square = Rect::from_min_size(pos2(corner.x - BTN, corner.y), Vec2::splat(BTN));

    // A button centres its icon by the cross alignment of the layout around it.
    let mut slot = ui.new_child(UiBuilder::new().max_rect(square).layout(Layout::right_to_left(Align::Center)));
    let look = BtnLook { size: Vec2::splat(BTN), is_enabled: true, is_active: false };

    icon_btn(&mut slot, theme, ICON_OPEN_IN_FULL, t!("player.floating_back").as_ref(), look).clicked()
}
