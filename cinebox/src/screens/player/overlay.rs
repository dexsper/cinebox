//! Floating auto-hiding player chrome: header (title) and footer (transport).

use cinebox_player::{SEEK_SECS, format_clock};
use egui::{
    Align, Align2, Area, Color32, CornerRadius, FontId, Frame, Id, Label, Layout, Margin, Order, Pos2, Rect, Response,
    Sense, Ui, UiBuilder, Vec2, pos2, vec2,
};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::{
    ICON_ARROW_BACK, ICON_BEDTIME, ICON_FORWARD_10, ICON_FULLSCREEN, ICON_FULLSCREEN_EXIT, ICON_PAUSE,
    ICON_PICTURE_IN_PICTURE_ALT, ICON_PLAY_ARROW, ICON_PLAYLIST_PLAY, ICON_REPLAY_10, ICON_SETTINGS, ICON_SKIP_NEXT,
    ICON_SKIP_PREVIOUS, ICON_VOLUME_MUTE, ICON_VOLUME_OFF, ICON_VOLUME_UP,
};
use rust_i18n::t;

use super::input::{SEEK_RUN_SECS, SeekRun, Third};
use crate::theme::{self, Theme};
use crate::widgets::text;
use crate::widgets::{backdrop, button, flyout, focus};

/// Seconds the overlay stays fully visible after the last input.
pub(super) const HOLD: f64 = 3.0;
/// Seconds the fade-out takes after [`HOLD`] elapses.
pub(super) const FADE: f64 = 0.3;

const FOOTER_H: f32 = 116.0;
pub(super) const BTN: f32 = 44.0;
pub(super) const BTN_GAP: f32 = 8.0;
const SEEK_H: f32 = 18.0;
const SEEK_TRACK_H: f32 = 4.0;
/// In hand: buttons and the seek bar's grip sized for a finger, the track as thin.
const TOUCH_BTN: f32 = 48.0;
const TOUCH_SEEK_H: f32 = 32.0;
const BACK_BTN: f32 = 32.0;
/// Around Back, so that the title stands in a frame about as tall as without it.
const BACK_INSET: i8 = 6;
/// The footer grows by what the touch sizes add.
const TOUCH_FOOTER_H: f32 = FOOTER_H + (TOUCH_BTN - BTN) + (TOUCH_SEEK_H - SEEK_H);
/// The seek indicator of a double tap: its distance from the video's side.
const SEEK_RUN_INSET: f32 = 0.17;
/// Seconds the seek indicator takes to fade after the run's last seek.
const SEEK_RUN_FADE: f64 = 0.25;
/// Between the sheet and the screen edge on a phone.
const SHEET_GAP: f32 = 8.0;
/// The seek indicator's disc.
const SEEK_RUN_RADIUS: f32 = 44.0;
const THUMB_RADIUS: f32 = 6.0;
/// Seconds the playhead stays grown with a relative seek's sum in it, and in which another seek adds to it.
const SEEK_MARK_HOLD: f64 = 1.0;
/// Seconds the grown playhead takes to shrink back after [`SEEK_MARK_HOLD`].
const SEEK_MARK_FADE: f64 = 0.25;
/// The grown playhead at its smallest.
const SEEK_MARK_RADIUS: f32 = 14.0;
/// Between the sum's text and the grown playhead's edge.
const SEEK_MARK_PAD: f32 = 5.0;

/// Auto-hide tracker: any input resets the clock, the overlay fades after
/// [`HOLD`] seconds over [`FADE`] seconds.
pub(super) struct Activity {
    last_at: f64,
}

impl Activity {
    #[must_use]
    pub(super) fn new() -> Self {
        Self { last_at: 0.0 }
    }

    pub(super) fn poke(&mut self, now: f64) {
        self.last_at = now;
    }

    /// Fade out right away.
    pub(super) fn hide(&mut self) {
        self.last_at = f64::NEG_INFINITY;
    }

    /// Overlay alpha: `1.0` while held, easing to `0.0` during the fade.
    #[must_use]
    pub(super) fn visual_t(&self, now: f64) -> f32 {
        let idle = now - self.last_at;
        if idle <= HOLD {
            return 1.0;
        }

        theme::fraction(1.0 - (idle - HOLD) / FADE)
    }
}

/// A run of relative seeks in one direction (arrows, double taps, the remote's skip keys).
#[derive(Debug, Clone, Copy)]
pub(super) struct SeekMark {
    at: f64,
    /// Signed sum of the run's seeks.
    secs: f64,
}

impl SeekMark {
    /// The mark after a seek by `delta` at `now`: `last` goes on while it shows and seeks the same way.
    #[must_use]
    pub(super) fn after(last: Option<Self>, delta: f64, now: f64) -> Self {
        let run = last.filter(|mark| mark.is_continued_by(delta, now));
        let before = run.map_or(0.0, |mark| mark.secs);

        Self { at: now, secs: before + delta }
    }

    /// `None` once the playhead is back to its size.
    #[must_use]
    pub(super) fn shown(self, now: f64) -> Option<ShownMark> {
        let since = now - self.at;
        let fade_left = SEEK_MARK_HOLD + SEEK_MARK_FADE - since;
        let grown = theme::fraction(fade_left / SEEK_MARK_FADE);

        (grown > 0.0).then_some(ShownMark { secs: self.secs, grown })
    }

    fn is_continued_by(self, delta: f64, now: f64) -> bool {
        let since = now - self.at;
        let is_held = since <= SEEK_MARK_HOLD;
        let is_same_way = self.secs.signum() == delta.signum();

        is_held && is_same_way
    }
}

/// A [`SeekMark`] as it shows this frame.
#[derive(Debug, Clone, Copy)]
pub(super) struct ShownMark {
    secs: f64,
    /// `1.0` while held, easing to `0.0` as the playhead shrinks back.
    grown: f32,
}

/// What the footer needs to render.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent states of the player and the device, each drawn on its own"
)]
pub(super) struct FooterView {
    pub time: f64,
    pub duration: f64,
    pub is_live: bool,
    pub is_paused: bool,
    pub is_muted: bool,
    pub volume: f64,
    /// The player has its own volume; otherwise the OS or the receiver sets it.
    pub has_volume_control: bool,
    pub file_count: usize,
    pub file_index: usize,
    pub has_next: bool,
    pub is_fullscreen: bool,
    /// The desktop window, which can go fullscreen or float above other apps.
    pub has_window_stages: bool,
    /// The arrows scrub the seek bar while it has focus.
    pub is_directional: bool,
    /// Fingers: bigger buttons and seek grip.
    pub is_touch: bool,
    /// The last relative seeks: the playhead grows and shows their sum.
    pub seek_mark: Option<ShownMark>,
    /// The sleep timer runs: its button keeps the active fill.
    pub is_sleep_on: bool,
}

/// Clicks and rects reported by one footer frame.
#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "one flag per footer button, each acted on by its own")]
pub(super) struct FooterOut {
    pub seek_to: Option<f64>,
    pub seek_rel: Option<f64>,
    pub is_pause_toggled: bool,
    pub is_prev_clicked: bool,
    pub is_next_clicked: bool,
    pub is_playlist_clicked: bool,
    pub is_settings_clicked: bool,
    pub is_sleep_clicked: bool,
    pub is_volume_clicked: bool,
    pub is_volume_hovered: bool,
    pub is_fullscreen_clicked: bool,
    pub is_floating_clicked: bool,
    pub seek_rect: Rect,
    /// The controls, from the clock down; `Rect::NOTHING` while hidden.
    pub rect: Rect,
    pub playlist_rect: Rect,
    pub settings_rect: Rect,
    pub sleep_rect: Rect,
    pub volume_rect: Rect,
    /// Play/pause, where the D-pad lands when the controls are called up.
    pub play_id: Id,
}

impl FooterOut {
    fn empty() -> Self {
        Self {
            seek_to: None,
            seek_rel: None,
            is_pause_toggled: false,
            is_prev_clicked: false,
            is_next_clicked: false,
            is_playlist_clicked: false,
            is_settings_clicked: false,
            is_sleep_clicked: false,
            is_volume_clicked: false,
            is_volume_hovered: false,
            is_fullscreen_clicked: false,
            is_floating_clicked: false,
            seek_rect: Rect::NOTHING,
            rect: Rect::NOTHING,
            playlist_rect: Rect::NOTHING,
            settings_rect: Rect::NOTHING,
            sleep_rect: Rect::NOTHING,
            volume_rect: Rect::NOTHING,
            play_id: Id::NULL,
        }
    }
}

/// Title over a scrim, top-left of the video.
///
/// `true` when Back beside it was clicked, which only a window without a Back of the system's has.
pub(super) fn header(ctx: &egui::Context, theme: &Theme, video: Rect, title: &str, alpha: f32) -> bool {
    if alpha <= 0.01 {
        return false;
    }

    let safe = video - crate::platform::edge_inset(ctx);
    let max_w = (safe.width() - 48.0).max(280.0);
    let has_back = !crate::platform::profile(ctx).has_system_back();
    let with_back = Margin { left: BACK_INSET, right: 14, top: BACK_INSET, bottom: BACK_INSET };
    let margin = if has_back { with_back } else { Margin::symmetric(14, 10) };

    let area = Area::new(Id::new("player-header")).order(Order::Foreground);
    let shown = area.fixed_pos(safe.left_top() + vec2(16.0, 16.0)).constrain(false).show(ctx, |ui| {
        ui.set_opacity(alpha);
        ui.set_max_width(max_w);
        let frame = Frame::new().fill(theme.badge_bg).corner_radius(theme.rounding(theme.radius_card));

        let framed = frame.inner_margin(margin).show(ui, |ui| {
            ui.set_max_width(max_w - margin.sum().x);
            let label = Label::new(text::title(theme, title, theme.text_subtitle)).wrap();
            if !has_back {
                ui.add(label);
                return false;
            }

            let row = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = BTN_GAP;
                let look = BtnLook { size: Vec2::splat(BACK_BTN), is_enabled: true, is_active: false };
                let back = icon_btn(ui, theme, ICON_ARROW_BACK, t!("nav.back").as_ref(), look);
                ui.add(label);

                back.clicked()
            });

            row.inner
        });

        framed.inner
    });

    shown.inner
}

/// Transport bar over the bottom of the video.
pub(super) fn footer(ctx: &egui::Context, theme: &Theme, video: Rect, view: &FooterView, alpha: f32) -> FooterOut {
    let mut out = FooterOut::empty();
    if alpha <= 0.01 {
        return out;
    }

    // The scrim runs to the screen edges; the controls keep clear of them.
    let safe = video - crate::platform::edge_inset(ctx);
    let footer_h = if view.is_touch { TOUCH_FOOTER_H } else { FOOTER_H };
    let top = safe.bottom() - footer_h;
    let rect = Rect::from_min_max(pos2(video.left(), top), video.right_bottom());
    let controls = Rect::from_x_y_ranges(safe.x_range(), top..=safe.bottom());
    out.rect = controls;

    Area::new(Id::new("player-footer")).order(Order::Foreground).fixed_pos(rect.min).constrain(false).show(ctx, |ui| {
        ui.set_opacity(alpha);
        scrim(ui, rect, theme);

        let inner = controls.shrink2(vec2(20.0, 0.0));
        let mut body = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));

        body.add_space(14.0);
        clock_row(&mut body, theme, view);

        seek_bar(&mut body, theme, view, &mut out);

        body.add_space(6.0);
        buttons_row(&mut body, theme, view, &mut out);
    });

    out
}

fn clock_row(ui: &mut Ui, theme: &Theme, view: &FooterView) {
    let end = if view.is_live { t!("player.live").into_owned() } else { format_clock(view.duration) };

    ui.horizontal(|ui| {
        ui.label(text::field_label(theme, format_clock(view.time)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(text::field_label(theme, end));
        });
    });
}

fn seek_bar(ui: &mut Ui, theme: &Theme, view: &FooterView, out: &mut FooterOut) {
    let width = ui.available_width();
    let height = if view.is_touch { TOUCH_SEEK_H } else { SEEK_H };

    if view.is_live {
        let (_, rect) = ui.allocate_space(vec2(width, height));
        out.seek_rect = rect;
        return;
    }

    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
    let response = button::pointing(response);
    out.seek_rect = rect;

    if view.is_directional && response.has_focus() {
        focus::hold_arrows(ui, response.id, true, false);
        out.seek_rel = arrow_seek(ui);
    }

    let played = if view.duration > 0.0 { theme::fraction(view.time / view.duration) } else { 0.0 };

    let track = Rect::from_center_size(rect.center(), vec2(rect.width(), SEEK_TRACK_H));
    ui.painter().rect_filled(track, CornerRadius::same(2), theme.progress_track);

    let mut fill = track;
    fill.max.x = track.left() + track.width() * played;
    ui.painter().rect_filled(fill, CornerRadius::same(2), theme.progress_fill);

    let thumb = pos2(fill.max.x, track.center().y);
    let is_engaged = response.hovered() || response.dragged() || response.has_focus();
    match view.seek_mark {
        Some(mark) => grown_thumb(ui, theme, thumb, mark),
        None if is_engaged => {
            ui.painter().circle_filled(thumb, THUMB_RADIUS, theme.progress_fill);
        }
        None => {}
    }

    let is_scrubbing = response.clicked() || response.dragged();
    if !is_scrubbing || view.duration <= 0.0 {
        return;
    }

    let Some(pos) = response.interact_pointer_pos() else { return };

    let picked = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    out.seek_to = Some(f64::from(picked) * view.duration);
}

fn grown_thumb(ui: &Ui, theme: &Theme, center: Pos2, mark: ShownMark) {
    ui.ctx().request_repaint();
    let painter = ui.painter();
    let label = signed_secs(mark.secs);
    let font = theme.ui_font(theme.text_small);
    let text_color = theme.video_bg.gamma_multiply(mark.grown);
    let galley = painter.layout_no_wrap(label, font, text_color);

    let half_text = galley.size().x / 2.0;
    let full = (half_text + SEEK_MARK_PAD).max(SEEK_MARK_RADIUS);
    let radius = egui::lerp(THUMB_RADIUS..=full, mark.grown);
    painter.circle_filled(center, radius, theme.progress_fill);

    let text_pos = Align2::CENTER_CENTER.anchor_size(center, galley.size()).min;
    painter.galley(text_pos, galley, text_color);
}

/// `+20` or `−10`, with a true minus sign.
fn signed_secs(secs: f64) -> String {
    format!("{:+}", secs.round()).replace('-', "−")
}

/// Left/Right on the focused seek bar.
fn arrow_seek(ui: &Ui) -> Option<f64> {
    if ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
        return Some(-SEEK_SECS);
    }

    if ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
        return Some(SEEK_SECS);
    }

    None
}

fn buttons_row(ui: &mut Ui, theme: &Theme, view: &FooterView, out: &mut FooterOut) {
    let btn = if view.is_touch { TOUCH_BTN } else { BTN };
    let row_h = btn + 4.0;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());

    let right_left = right_cluster(ui, theme, view, row, out);
    let row = Row { rect: row, btn, right_left };
    center_cluster(ui, theme, view, row, out);
}

/// The buttons' row, their size and where the right cluster begins.
#[derive(Clone, Copy)]
struct Row {
    rect: Rect,
    btn: f32,
    right_left: f32,
}

fn center_cluster(ui: &mut Ui, theme: &Theme, view: &FooterView, row: Row, out: &mut FooterOut) {
    let has_file_skip = view.file_count > 1;
    let count: u8 = if has_file_skip { 5 } else { 3 };
    let width = f32::from(count) * row.btn + f32::from(count - 1) * BTN_GAP;
    let mut cluster = Rect::from_center_size(row.rect.center(), vec2(width, row.rect.height()));

    // A phone turning upright, or the narrowest desktop window with a playlist, is too narrow for both clusters.
    let overlap = cluster.right() + BTN_GAP - row.right_left;
    if overlap > 0.0 {
        cluster = cluster.translate(vec2(-overlap, 0.0));
    }

    let mut center = ui.new_child(UiBuilder::new().max_rect(cluster).layout(Layout::left_to_right(Align::Center)));
    center.spacing_mut().item_spacing.x = BTN_GAP;
    let on = BtnLook { size: Vec2::splat(row.btn), is_enabled: true, is_active: false };

    if has_file_skip {
        let look = BtnLook { is_enabled: view.file_index > 0, ..on };
        let prev = icon_btn(&mut center, theme, ICON_SKIP_PREVIOUS, t!("nav.back").as_ref(), look);
        out.is_prev_clicked = prev.clicked();
    }

    if view.is_live {
        center.allocate_space(on.size);
    } else if icon_btn(&mut center, theme, ICON_REPLAY_10, "−10s", on).clicked() {
        out.seek_rel = Some(-SEEK_SECS);
    }

    let icon = if view.is_paused { ICON_PLAY_ARROW } else { ICON_PAUSE };
    let hint = if view.is_paused { t!("player.play") } else { t!("player.pause") };
    let play = icon_btn(&mut center, theme, icon, hint.as_ref(), on);
    out.is_pause_toggled = play.clicked();
    out.play_id = play.id;

    if view.is_live {
        center.allocate_space(on.size);
    } else if icon_btn(&mut center, theme, ICON_FORWARD_10, "+10s", on).clicked() {
        out.seek_rel = Some(SEEK_SECS);
    }

    if has_file_skip {
        let look = BtnLook { is_enabled: view.has_next, ..on };
        let next = icon_btn(&mut center, theme, ICON_SKIP_NEXT, t!("player.next").as_ref(), look);
        out.is_next_clicked = next.clicked();
    }
}

/// Returns the left edge of the buttons it drew.
fn right_cluster(ui: &mut Ui, theme: &Theme, view: &FooterView, row: Rect, out: &mut FooterOut) -> f32 {
    let side = if view.is_touch { TOUCH_BTN } else { BTN };
    let on = BtnLook { size: Vec2::splat(side), is_enabled: true, is_active: false };
    let mut right = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = BTN_GAP;

    if view.has_window_stages {
        let (fullscreen_icon, fullscreen_hint) = if view.is_fullscreen {
            (ICON_FULLSCREEN_EXIT, t!("player.exit_fullscreen"))
        } else {
            (ICON_FULLSCREEN, t!("player.fullscreen"))
        };
        let fullscreen = icon_btn(&mut right, theme, fullscreen_icon, fullscreen_hint.as_ref(), on);
        out.is_fullscreen_clicked = fullscreen.clicked();

        let floating = icon_btn(&mut right, theme, ICON_PICTURE_IN_PICTURE_ALT, t!("player.floating").as_ref(), on);
        out.is_floating_clicked = floating.clicked();
    }

    if view.has_volume_control {
        let volume = icon_btn(&mut right, theme, volume_icon(view), t!("player.volume").as_ref(), on);
        out.is_volume_clicked = volume.clicked();
        out.is_volume_hovered = volume.hovered();
        out.volume_rect = volume.rect;
    }

    let settings = icon_btn(&mut right, theme, ICON_SETTINGS, t!("nav.settings").as_ref(), on);
    out.is_settings_clicked = settings.clicked();
    out.settings_rect = settings.rect;

    let sleep_look = BtnLook { is_active: view.is_sleep_on, ..on };
    let sleep = icon_btn(&mut right, theme, ICON_BEDTIME, t!("player.sleep.title").as_ref(), sleep_look);
    out.is_sleep_clicked = sleep.clicked();
    out.sleep_rect = sleep.rect;

    let playlist = if view.file_count > 1 {
        Some(icon_btn(&mut right, theme, ICON_PLAYLIST_PLAY, t!("player.playlist").as_ref(), on))
    } else {
        None
    };

    let Some(playlist) = playlist else {
        return right.min_rect().left();
    };

    out.is_playlist_clicked = playlist.clicked();
    out.playlist_rect = playlist.rect;

    right.min_rect().left()
}

fn volume_icon(view: &FooterView) -> MaterialIcon {
    if view.is_muted {
        return ICON_VOLUME_OFF;
    }

    if view.volume <= 0.5 {
        return ICON_VOLUME_MUTE;
    }

    ICON_VOLUME_UP
}

/// A footer button's size, whether it takes clicks and whether what it turns on is on.
#[derive(Clone, Copy)]
pub(super) struct BtnLook {
    pub size: Vec2,
    pub is_enabled: bool,
    pub is_active: bool,
}

pub(super) fn icon_btn(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, hint: &str, look: BtnLook) -> Response {
    let BtnLook { size, is_enabled, is_active } = look;
    let ghost = button::Ghost {
        icon,
        icon_size: theme.text_cta_icon,
        hint,
        size,
        radius: theme.radius_card,
        idle: if is_active { theme.widget_active } else { theme.chrome_btn_idle },
        hover: theme.chrome_btn_hover,
        is_enabled,
    };

    button::pointing(button::ghost(ui, theme, &ghost))
}

/// In hand the player's popups hang as a sheet down the right of the screen,
/// as tall as it is clear of the system bars and the cutout; the caller
/// scrolls what does not fit.
pub(super) fn side_sheet(
    ctx: &egui::Context,
    theme: &Theme,
    placement: flyout::Placement,
    content: impl FnOnce(&mut Ui, &Theme),
) -> flyout::FlyoutOut {
    let flyout::Placement { id, anchor, width } = placement;
    let safe = (ctx.content_rect() - crate::platform::edge_inset(ctx)).shrink(SHEET_GAP);
    let frame_w = 2.0 * (f32::from(flyout::PAD) + theme::EDGE_W);
    let outer_w = (width + frame_w).min(safe.width());
    let inner = vec2(outer_w - frame_w, safe.height() - frame_w);

    let response = Area::new(Id::new(id))
        .order(Order::Foreground)
        .fixed_pos(pos2(safe.right() - outer_w, safe.top()))
        .constrain(false)
        .show(ctx, |ui| {
            focus::trap(ui);
            flyout::frame(theme, flyout::PAD).show(ui, |ui| {
                ui.set_min_size(inner);
                ui.set_max_size(inner);
                content(ui, theme);
            });
        })
        .response;

    let rect = response.rect;
    let dismissed = flyout::pressed_outside(ctx, rect, anchor);

    flyout::FlyoutOut { rect, dismissed }
}

/// The seconds a run of double taps has sought, over the side it sought from.
pub(super) fn seek_run(ui: &Ui, theme: &Theme, video: Rect, run: SeekRun, now: f64) {
    let since = now - run.at;
    let alpha = theme::fraction((SEEK_RUN_SECS + SEEK_RUN_FADE - since) / SEEK_RUN_FADE);
    if alpha <= 0.0 {
        return;
    }

    ui.ctx().request_repaint();
    let inset = video.width() * SEEK_RUN_INSET;
    let (x, icon) = match run.third {
        Third::Left => (video.left() + inset, ICON_REPLAY_10),
        Third::Middle | Third::Right => (video.right() - inset, ICON_FORWARD_10),
    };

    let painter = ui.painter();
    let center = pos2(x, video.center().y);
    painter.circle_filled(center, SEEK_RUN_RADIUS, theme.badge_bg.gamma_multiply(alpha));

    let icon_font = FontId::new(theme.text_cta_icon, icon.font_family());
    let label_y = center.y + SEEK_RUN_RADIUS * 0.45;
    let icon_pos = pos2(x, center.y - SEEK_RUN_RADIUS * 0.15);
    let color = theme.title.gamma_multiply(alpha);
    painter.text(icon_pos, Align2::CENTER_CENTER, icon.codepoint, icon_font, color);

    let label = format!("{}s", signed_secs(run.secs));
    painter.text(pos2(x, label_y), Align2::CENTER_CENTER, label, theme.ui_font(theme.text_small), color);
}

/// Bottom scrim: transparent at the top edge, dark at the bottom.
fn scrim(ui: &Ui, rect: Rect, theme: &Theme) {
    let (clear, dark) = (Color32::TRANSPARENT, theme.badge_bg);

    backdrop::paint_gradient(ui, rect, [clear, clear, dark, dark]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_holds_then_fades() {
        let mut activity = Activity::new();
        activity.poke(10.0);

        assert!((activity.visual_t(10.0) - 1.0).abs() < f32::EPSILON);
        assert!((activity.visual_t(10.0 + HOLD) - 1.0).abs() < f32::EPSILON);

        let mid = activity.visual_t(10.0 + HOLD + FADE / 2.0);
        assert!(mid > 0.0 && mid < 1.0, "{mid}");

        assert!((activity.visual_t(10.0 + HOLD + FADE) - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn poke_restores_visibility() {
        let mut activity = Activity::new();
        activity.poke(0.0);
        assert!(activity.visual_t(100.0) < f32::EPSILON);

        activity.poke(100.0);
        assert!((activity.visual_t(100.0) - 1.0).abs() < f32::EPSILON);
    }
}
