//! The desktop window while the player has it: as the app left it, over the
//! whole screen, or shrunk into a small window above other apps (picture in
//! picture). A window the OS owns stays as the OS keeps it.

use egui::viewport::WindowLevel;
use egui::{Rect, Vec2, ViewportCommand, vec2};

use crate::platform;

/// The floating window as it opens, in points.
const FLOATING_SIZE: Vec2 = vec2(400.0, 225.0);
/// The smallest the floating window may be dragged to.
const FLOATING_MIN_SIZE: Vec2 = vec2(240.0, 135.0);
/// Between the floating window and the corner of the window it shrank into.
const FLOATING_INSET: f32 = 16.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Stage {
    #[default]
    Windowed,

    Fullscreen,

    /// Small and above other apps' windows, with nothing but the video in it.
    Floating,
}

/// The window as the app had it, put back when the player gives it up.
#[derive(Debug, Clone, Copy, Default)]
struct Placement {
    outer: Option<Rect>,
    inner_size: Option<Vec2>,
    is_maximized: bool,
}

#[derive(Debug, Default)]
pub(super) struct PlayerWindow {
    stage: Stage,
    /// Saved as the window leaves [`Stage::Windowed`].
    windowed: Placement,
}

impl Placement {
    fn of(ctx: &egui::Context) -> Self {
        ctx.input(|input| {
            let viewport = input.viewport();

            Self {
                outer: viewport.outer_rect,
                inner_size: viewport.inner_rect.map(|inner| inner.size()),
                is_maximized: viewport.maximized.unwrap_or(false),
            }
        })
    }

    fn put_back(self, ctx: &egui::Context) {
        if let Some(size) = self.inner_size {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        }

        if let Some(outer) = self.outer {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(outer.min));
        }
    }
}

impl PlayerWindow {
    #[cfg(test)]
    pub(super) fn with_stage(stage: Stage) -> Self {
        Self { stage, windowed: Placement::default() }
    }

    #[must_use]
    pub(super) fn stage(&self) -> Stage {
        self.stage
    }

    /// Does nothing where the OS owns the window.
    pub(super) fn set(&mut self, ctx: &egui::Context, stage: Stage) {
        if self.stage == stage {
            return;
        }

        if !platform::profile(ctx).is_desktop_window() {
            return;
        }

        if self.stage == Stage::Windowed {
            self.windowed = Placement::of(ctx);
        }

        leave(ctx, self.stage, self.windowed);
        enter(ctx, stage, self.windowed);
        self.stage = stage;
    }

    /// Keeps fullscreen when the OS maximizes the window or takes it out of
    /// fullscreen behind the app's back.
    pub(super) fn sync(&mut self, ctx: &egui::Context) {
        if self.stage != Stage::Fullscreen {
            return;
        }

        let is_maximized = ctx.input(|input| input.viewport().maximized).unwrap_or(false);
        if is_maximized {
            self.windowed.is_maximized = true;
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        }

        let is_os_fullscreen = ctx.input(|input| input.viewport().fullscreen).unwrap_or(true);
        if !is_os_fullscreen {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
    }
}

fn leave(ctx: &egui::Context, stage: Stage, windowed: Placement) {
    match stage {
        Stage::Windowed => {}
        Stage::Fullscreen => ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false)),
        Stage::Floating => {
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::Normal));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(crate::MIN_WINDOW_SIZE));
            windowed.put_back(ctx);
        }
    }
}

fn enter(ctx: &egui::Context, stage: Stage, windowed: Placement) {
    match stage {
        Stage::Windowed => {
            if windowed.is_maximized {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
        }
        Stage::Fullscreen => {
            unmaximize(ctx, windowed);
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
        }
        Stage::Floating => {
            unmaximize(ctx, windowed);
            float(ctx, windowed);
        }
    }
}

/// A maximized undecorated window overhangs the screen edges on Windows, and
/// going fullscreen from it keeps that stale geometry (the footer lands below
/// the screen); a maximized window also ignores a new size.
fn unmaximize(ctx: &egui::Context, windowed: Placement) {
    if windowed.is_maximized {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
    }
}

/// Into the bottom right corner of the window it was.
fn float(ctx: &egui::Context, windowed: Placement) {
    // The smaller minimum first: the OS holds a new size to the minimum it has.
    ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(FLOATING_MIN_SIZE));
    ctx.send_viewport_cmd(ViewportCommand::InnerSize(FLOATING_SIZE));

    if let Some(outer) = windowed.outer {
        let corner = outer.right_bottom() - Vec2::splat(FLOATING_INSET);
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(corner - FLOATING_SIZE));
    }

    ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
}
