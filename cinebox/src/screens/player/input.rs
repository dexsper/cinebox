//! Keyboard shortcuts, escape handling, and OS fullscreen bookkeeping.

use std::time::Duration;

use cinebox_player::SEEK_SECS;
use egui::{Id, Key, Response, Ui, Vec2, ViewportCommand};

use super::settings_popup::Page;
use super::{PlayerPhase, PlayerScreen, Popup};
use crate::platform;
use crate::services::Services;
use crate::widgets::focus;

impl PlayerScreen {
    /// Escape while the player is on screen: leave a settings submenu, close
    /// a popup, then exit fullscreen. `true` when consumed (navigation must not pop).
    pub(crate) fn consume_escape(&mut self, ctx: &egui::Context) -> bool {
        match self.popup {
            Popup::None => {}
            Popup::Settings(page) if page != Page::Root => {
                self.turn_settings_page(page, Page::Root);
                return true;
            }
            Popup::Settings(_) | Popup::Playlist | Popup::Volume | Popup::Sleep => {
                self.popup = Popup::None;
                return true;
            }
        }

        if self.is_fullscreen {
            self.set_fullscreen(ctx, false);
            return true;
        }

        // Back from the controls returns the D-pad to the video before leaving.
        if self.has_controls_focus && platform::profile(ctx).is_directional() {
            self.has_controls_focus = false;
            self.activity.hide();
            return true;
        }

        false
    }

    pub(super) fn handle_keys(&mut self, ui: &Ui, svc: &Services) {
        if !matches!(self.phase, Some(PlayerPhase::Playing(_))) {
            return;
        }

        if ui.input(|i| i.key_pressed(Key::Space)) {
            self.toggle(svc);
            self.focus_play_from_remote(ui.ctx());
        }

        // With a D-pad the arrows also walk the controls; they seek only from the video.
        let is_directional = platform::profile(ui.ctx()).is_directional();
        let is_on_video = ui.ctx().memory(|mem| mem.has_focus(video_id()));
        if is_directional && !is_on_video {
            return;
        }

        let now = ui.input(|i| i.time);
        if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
            self.seek_rel(svc, -SEEK_SECS, now);
        }

        if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
            self.seek_rel(svc, SEEK_SECS, now);
        }
    }

    /// The video holds D-pad focus while nothing else does, so the arrows seek
    /// and OK pauses. `true` when Up/Down asked for the controls.
    pub(super) fn dpad_video_focus(&mut self, ui: &Ui, video: &Response, is_popup_open: bool, now: f64) -> bool {
        if !platform::profile(ui.ctx()).is_directional() {
            return false;
        }

        focus::hold_arrows(ui, video.id, true, true);

        let is_unfocused = ui.ctx().memory(egui::Memory::focused).is_none();
        let is_returning = is_popup_open || focus::popup_was_open(ui.ctx());
        if is_unfocused && !is_returning {
            video.request_focus();
            return false;
        }

        if !video.has_focus() {
            return false;
        }

        let is_vertical = ui.input(|i| i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::ArrowDown));
        if is_vertical {
            self.activity.poke(now);
        }

        is_vertical
    }

    pub(super) fn update_activity(&mut self, ui: &Ui, now: f64) {
        if platform::profile(ui.ctx()).is_handheld() {
            self.update_touch_activity(ui, now);
            return;
        }

        let has_interacted = ui.input(|i| {
            i.pointer.delta() != Vec2::ZERO
                || i.pointer.any_down()
                || i.smooth_scroll_delta != Vec2::ZERO
                || i.events.iter().any(is_activity_key)
        });

        if has_interacted {
            self.activity.poke(now);
        }
    }

    /// On touch a finger resting on the video says nothing: a tap shows or
    /// hides the controls. A touch keeps them up only while they show.
    fn update_touch_activity(&mut self, ui: &Ui, now: f64) {
        let is_shown = self.activity.visual_t(now) > 0.0;
        let has_touched = ui.input(|i| i.pointer.any_down() || i.events.iter().any(is_activity_key));
        if is_shown && has_touched {
            self.activity.poke(now);
        }
    }

    /// A tap on the video this frame, or a single tap's wait running out.
    /// `tap_x` is where the tap landed as a share of the video's width.
    /// Returns the seek a double tap asks for.
    pub(super) fn video_tap(&mut self, ctx: &egui::Context, now: f64, tap_x: Option<f32>) -> Option<f64> {
        let action = self.taps.take(now, tap_x);
        if let Some(wait) = self.taps.wait_left(now) {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }

        match action? {
            TapAction::Controls => {
                self.toggle_controls(now);
                None
            }
            TapAction::Seek(secs) => Some(secs),
        }
    }

    /// A mouse click on the video this frame, or a single click's wait running out.
    pub(super) fn mouse_click(&mut self, ctx: &egui::Context, now: f64, is_clicked: bool) -> Option<ClickAction> {
        let action = self.clicks.take(now, is_clicked);
        if let Some(wait) = self.clicks.wait_left(now) {
            ctx.request_repaint_after(Duration::from_secs_f64(wait));
        }

        action
    }

    fn toggle_controls(&mut self, now: f64) {
        if self.activity.visual_t(now) > 0.0 {
            self.activity.hide();
            return;
        }

        self.activity.poke(now);
    }

    pub(super) fn set_fullscreen(&mut self, ctx: &egui::Context, is_on: bool) {
        if self.is_fullscreen == is_on {
            return;
        }

        // A window the OS owns is always full screen.
        if !platform::profile(ctx).is_desktop_window() {
            return;
        }

        self.is_fullscreen = is_on;
        if is_on {
            // A maximized undecorated window overhangs the screen edges on
            // Windows; going borderless-fullscreen from it keeps that stale
            // geometry (footer lands below the screen). Un-maximize first.
            self.was_maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
            if self.was_maximized {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
            }

            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
            return;
        }

        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        if self.was_maximized {
            self.was_maximized = false;
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
    }

    pub(super) fn sync_fullscreen(&mut self, ctx: &egui::Context) {
        if !self.is_fullscreen {
            return;
        }

        let is_maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
        if is_maximized {
            self.was_maximized = true;
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        }

        let is_os_fullscreen = ctx.input(|i| i.viewport().fullscreen).unwrap_or(true);
        if !is_os_fullscreen {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
    }
}

/// Any key shows the controls, except Back, which may be hiding them.
fn is_activity_key(event: &egui::Event) -> bool {
    let egui::Event::Key { key, .. } = event else { return false };

    *key != Key::Escape
}

/// The video surface; on TV it is the D-pad's resting place.
pub(super) fn video_id() -> Id {
    Id::new("player-video")
}

/// Seconds a second tap may follow the first and still make a double tap.
const DOUBLE_TAP_SECS: f64 = 0.3;
/// Seconds a second click may follow the first and still make a double click:
/// Windows' default, which hands are used to; egui's own 0.3 is too quick.
const DOUBLE_CLICK_SECS: f64 = 0.5;
/// Seconds after a seek by double tap in which another double tap on that side adds to the same run.
pub(super) const SEEK_RUN_SECS: f64 = 0.7;

/// Where on the video a tap landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Third {
    Left,
    Middle,
    Right,
}

impl Third {
    fn of(x_share: f32) -> Self {
        if x_share < 1.0 / 3.0 {
            return Self::Left;
        }

        if x_share > 2.0 / 3.0 {
            return Self::Right;
        }

        Self::Middle
    }

    /// The seek a double tap here asks for; none in the middle.
    fn seek(self) -> Option<f64> {
        match self {
            Self::Left => Some(-SEEK_SECS),
            Self::Middle => None,
            Self::Right => Some(SEEK_SECS),
        }
    }
}

/// The run of seeks by double tap on one side, for the indicator.
#[derive(Debug, Clone, Copy)]
pub(super) struct SeekRun {
    pub at: f64,
    pub third: Third,
    /// Signed sum of the run's seeks.
    pub secs: f64,
}

impl SeekRun {
    fn is_continued_by(self, third: Third, now: f64) -> bool {
        let since = now - self.at;
        let is_held = since <= SEEK_RUN_SECS;

        is_held && self.third == third
    }
}

/// What the taps on the video settled on.
#[derive(Debug, Clone, Copy, PartialEq)]
enum TapAction {
    Controls,
    Seek(f64),
}

/// Taps on a touch screen's video. Only a double tap on a side seeks. A tap
/// there waits out [`DOUBLE_TAP_SECS`] before it counts as a single tap, so
/// that a double tap seeks without flashing the controls first.
#[derive(Debug, Default)]
pub(super) struct Taps {
    /// A tap on a side still waiting to know whether a second follows.
    pending: Option<(f64, Third)>,
    pub run: Option<SeekRun>,
}

impl Taps {
    fn take(&mut self, now: f64, tap_x: Option<f32>) -> Option<TapAction> {
        let Some(x_share) = tap_x else { return self.expire(now) };

        let third = Third::of(x_share);
        let Some(secs) = third.seek() else {
            self.pending = None;
            return Some(TapAction::Controls);
        };

        let is_double = self.pending.is_some_and(|(at, first)| first == third && now - at <= DOUBLE_TAP_SECS);
        if !is_double {
            // A tap elsewhere settles the one before it as a single tap.
            let settled = self.pending.replace((now, third));
            return settled.map(|_| TapAction::Controls);
        }

        let run = self.run.filter(|run| run.is_continued_by(third, now));
        let before = run.map_or(0.0, |run| run.secs);
        self.pending = None;
        self.run = Some(SeekRun { at: now, third, secs: before + secs });

        Some(TapAction::Seek(secs))
    }

    fn expire(&mut self, now: f64) -> Option<TapAction> {
        let (at, _) = self.pending?;
        if now - at <= DOUBLE_TAP_SECS {
            return None;
        }

        self.pending = None;
        Some(TapAction::Controls)
    }

    /// Seconds until the waiting tap counts as a single tap.
    fn wait_left(&self, now: f64) -> Option<f64> {
        let (at, _) = self.pending?;

        Some((DOUBLE_TAP_SECS - (now - at)).max(0.0))
    }
}

/// What the mouse clicks on the video settled on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ClickAction {
    Pause,
    Fullscreen,
}

/// Mouse clicks on the video. A click waits out [`DOUBLE_CLICK_SECS`] before
/// it pauses, so that a double click toggles fullscreen without a pause between.
#[derive(Debug, Default)]
pub(super) struct Clicks {
    /// A click still waiting to know whether a second follows.
    pending: Option<f64>,
}

impl Clicks {
    fn take(&mut self, now: f64, is_clicked: bool) -> Option<ClickAction> {
        // A click that comes after the wait ran out, before a frame noticed, still pauses.
        let settled = self.expire(now);
        if !is_clicked {
            return settled;
        }

        if self.pending.take().is_some() {
            return Some(ClickAction::Fullscreen);
        }

        self.pending = Some(now);

        settled
    }

    fn expire(&mut self, now: f64) -> Option<ClickAction> {
        let at = self.pending?;
        let since = now - at;
        if since <= DOUBLE_CLICK_SECS {
            return None;
        }

        self.pending = None;
        Some(ClickAction::Pause)
    }

    fn wait_left(&self, now: f64) -> Option<f64> {
        let at = self.pending?;
        let since = now - at;

        Some((DOUBLE_CLICK_SECS - since).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::super::settings_popup::Page;
    use super::super::{PlayerScreen, Popup};

    #[test]
    fn escape_leaves_a_settings_submenu_for_its_row() {
        let ctx = egui::Context::default();
        let mut screen = PlayerScreen { popup: Popup::Settings(Page::Speed), ..PlayerScreen::default() };

        assert!(screen.consume_escape(&ctx));
        assert!(screen.popup == Popup::Settings(Page::Root));
        assert_eq!(screen.settings_left, Some(Page::Speed));

        assert!(screen.consume_escape(&ctx));
        assert!(screen.popup == Popup::None);
    }

    #[test]
    fn escape_closes_popup_before_leaving_fullscreen() {
        let ctx = egui::Context::default();
        let mut screen = PlayerScreen { is_fullscreen: true, popup: Popup::Playlist, ..PlayerScreen::default() };

        assert!(screen.consume_escape(&ctx));
        assert!(screen.popup == Popup::None);
        assert!(screen.is_fullscreen);

        assert!(screen.consume_escape(&ctx));
        assert!(!screen.is_fullscreen);

        assert!(!screen.consume_escape(&ctx));
    }
}
