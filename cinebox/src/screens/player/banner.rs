//! Banners over the bottom-right of the video: Cancel beside an action whose
//! button fills as its countdown runs. Several stack upwards from the footer.

use std::borrow::Cow;

use egui::{Area, Frame, Id, LayerId, Margin, Order, Rect, Response, Ui, Vec2, pos2};
use rust_i18n::t;

use crate::theme::Theme;
use crate::widgets::button::{self, Opts};
use crate::widgets::focus;

const BOTTOM_GAP: f32 = 12.0;
const RIGHT_MARGIN: f32 = 20.0;
const BTN_SIZE: Vec2 = Vec2::new(130.0, 36.0);
/// In hand: as tall as a finger needs.
const TOUCH_BTN_SIZE: Vec2 = Vec2::new(130.0, 48.0);
const BTN_GAP: f32 = 8.0;
const IDLE_OPACITY: f32 = 0.45;

/// The button the D-pad lands on when a banner appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Landing {
    Action,
    Cancel,
}

/// How far a banner's countdown has run.
#[derive(Debug, Clone, Copy)]
pub(super) struct Countdown {
    /// From 0 to 1.
    pub share: f32,
    /// It moves on its own, so every frame repaints; a paused one stands still.
    pub is_running: bool,
}

/// One banner as it shows this frame.
#[derive(Debug)]
pub(super) struct Banner<'a> {
    /// Tells the banners apart: egui keeps their areas and focus by it.
    pub id: &'static str,
    pub action: Cow<'a, str>,
    /// `None` while no countdown runs.
    pub countdown: Option<Countdown>,
    pub landing: Landing,
    /// Off the D-pad, Enter presses the action wherever the focus is, unless another banner holds it.
    pub has_enter_shortcut: bool,
}

#[derive(Debug, Default)]
pub(super) struct BannerOut {
    pub is_action_clicked: bool,
    pub is_cancel_clicked: bool,
}

/// Where the banners go.
#[derive(Debug, Clone, Copy)]
pub(super) struct Place {
    pub video: Rect,
    /// What the lowest banner sits above; `Rect::NOTHING` while the footer is hidden.
    pub floor: Rect,
}

/// Draws `banners` upwards, the first lowest; a `None` leaves no gap. A
/// banner never takes the focus from another one: an OK meant for the first
/// must not land on the one that just appeared.
pub(super) fn show<const N: usize>(
    ctx: &egui::Context,
    theme: &Theme,
    place: Place,
    banners: [Option<Banner<'_>>; N],
) -> [BannerOut; N] {
    let focused_layer = focus::focused_layer(ctx);
    let ids = banners.each_ref().map(|banner| banner.as_ref().map(|banner| Id::new(banner.id)));
    let held_by = ids.iter().flatten().copied().find(|id| focused_layer == Some(LayerId::new(Order::Foreground, *id)));

    let mut floor = place.floor;

    banners.map(|banner| {
        let Some(banner) = banner else { return BannerOut::default() };

        let spot = Spot { video: place.video, floor, held_by };
        let (out, rect) = show_one(ctx, theme, spot, &banner);
        floor = rect;

        out
    })
}

/// Where one banner goes and which banner holds the focus.
#[derive(Clone, Copy)]
struct Spot {
    video: Rect,
    floor: Rect,
    held_by: Option<Id>,
}

/// The clicks, and the rect drawn: the next banner's floor.
fn show_one(ctx: &egui::Context, theme: &Theme, spot: Spot, banner: &Banner<'_>) -> (BannerOut, Rect) {
    let safe = spot.video - crate::platform::edge_inset(ctx);
    let base = if spot.floor == Rect::NOTHING { safe.bottom() } else { spot.floor.top() };
    let anchor = pos2(safe.right() - RIGHT_MARGIN, base - BOTTOM_GAP);
    let area_id = Id::new(banner.id);

    let profile = crate::platform::profile(ctx);
    let is_directional = profile.is_directional();
    let previous = ctx.read_response(area_id);
    let has_appeared = previous.is_none();
    let is_pointed = previous.as_ref().is_some_and(Response::contains_pointer);
    let is_focused = is_directional && spot.held_by == Some(area_id);
    let is_held_elsewhere = spot.held_by.is_some_and(|id| id != area_id);

    // A finger hovers nothing, so in hand the banner stays fully drawn.
    let is_touch = profile.is_handheld();
    let opacity = if is_pointed || is_focused || is_touch { 1.0 } else { IDLE_OPACITY };
    // On TV only when it appears: grabbing every frame would trap the D-pad.
    let wants_focus = if is_directional { has_appeared } else { banner.countdown.is_none() };
    let look = Look {
        size: if is_touch { TOUCH_BTN_SIZE } else { BTN_SIZE },
        can_grab_focus: wants_focus && !is_held_elsewhere,
        has_shortcut: banner.has_enter_shortcut && !is_directional && !is_held_elsewhere,
    };
    let mut out = BannerOut::default();

    let shown = Area::new(area_id)
        .order(Order::Foreground)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .fixed_pos(anchor)
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_opacity(opacity);
            Frame::new().inner_margin(Margin::ZERO).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = BTN_GAP;
                    out = buttons(ui, theme, banner, look);
                });
            });
        });

    if banner.countdown.is_some_and(|countdown| countdown.is_running) {
        ctx.request_repaint();
    }

    (out, shown.response.rect)
}

/// How the banner's buttons are drawn this frame.
#[derive(Clone, Copy)]
struct Look {
    size: Vec2,
    can_grab_focus: bool,
    /// Enter presses the action.
    has_shortcut: bool,
}

fn buttons(ui: &mut Ui, theme: &Theme, banner: &Banner<'_>, look: Look) -> BannerOut {
    let cancel_caption = t!("player.cancel");
    let cancel = button::label_response(ui, theme, cancel_caption.as_ref(), Opts::secondary(look.size));
    let action = button::label_response(ui, theme, banner.action.as_ref(), Opts::primary(look.size));

    let share = banner.countdown.map_or(0.0, |countdown| countdown.share);
    if share > 0.0 {
        let mut fill = action.rect;
        fill.max.x = action.rect.left() + action.rect.width() * share;
        ui.painter().rect_filled(fill, theme.rounding(theme.radius_card), theme.countdown_tint);
    }

    if look.can_grab_focus {
        let landing = match banner.landing {
            Landing::Action => &action,
            Landing::Cancel => &cancel,
        };
        landing.request_focus();
    }

    // A remote's OK clicks whatever is focused, Cancel included.
    let is_enter_pressed = look.has_shortcut && ui.input(|i| i.key_pressed(egui::Key::Enter));

    BannerOut { is_action_clicked: action.clicked() || is_enter_pressed, is_cancel_clicked: cancel.clicked() }
}
