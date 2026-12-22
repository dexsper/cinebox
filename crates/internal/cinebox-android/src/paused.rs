//! Frames while the activity is paused.
//!
//! winit stops drawing at `onPause` and drops the window's resizes until
//! `onResume`, but a paused activity is still on screen in the floating video
//! window. This wrapper around the app hands it the window's size and frames
//! itself then.

use std::time::{Duration, Instant};

use eframe::UserEvent;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::platform::android::activity::AndroidApp;
use winit::window::WindowId;

use crate::events;

/// How often a paused loop draws the floating window. winit ignores wake-ups
/// while paused, so only a timeout runs the loop.
const FLOATING_FRAME: Duration = Duration::from_millis(250);

pub struct PausedPainter<A> {
    app: A,
    android: AndroidApp,
    window: Option<WindowId>,
    /// The size the app last heard of.
    size: Option<PhysicalSize<u32>>,
}

impl<A> PausedPainter<A> {
    pub fn new(app: A, android: AndroidApp) -> Self {
        Self { app, android, window: None, size: None }
    }

    fn native_size(&self) -> Option<PhysicalSize<u32>> {
        let window = self.android.native_window()?;
        let width = u32::try_from(window.width()).ok()?;
        let height = u32::try_from(window.height()).ok()?;

        Some(PhysicalSize::new(width, height))
    }
}

impl<A: ApplicationHandler<UserEvent>> PausedPainter<A> {
    /// A resize winit dropped, and the frame the floating window needs.
    fn catch_up(&mut self, event_loop: &ActiveEventLoop) {
        let Some(id) = self.window else {
            return;
        };

        let Some(size) = self.native_size() else {
            return;
        };

        let is_resized = self.size != Some(size);
        if is_resized {
            self.size = Some(size);
            self.app.window_event(event_loop, id, WindowEvent::Resized(size));
        }

        let is_shown = events::picture_in_picture().is_shown();
        if is_resized || is_shown {
            self.app.window_event(event_loop, id, WindowEvent::RedrawRequested);
        }
    }
}

/// Wakes the loop for the next frame of the floating window, unless the app
/// asked for an earlier one. Kept while the window is only ready too, so its
/// opening is seen even if it comes after the activity paused.
fn keep_waking(event_loop: &ActiveEventLoop) {
    let next = Instant::now() + FLOATING_FRAME;
    let is_sooner = match event_loop.control_flow() {
        ControlFlow::Poll => true,
        ControlFlow::WaitUntil(at) => at <= next,
        ControlFlow::Wait => false,
    };

    if is_sooner {
        return;
    }

    event_loop.set_control_flow(ControlFlow::WaitUntil(next));
}

impl<A: ApplicationHandler<UserEvent>> ApplicationHandler<UserEvent> for PausedPainter<A> {
    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.app.new_events(event_loop, cause);
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.app.resumed(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        self.app.user_event(event_loop, event);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.window = Some(id);
        if let WindowEvent::Resized(size) = event {
            self.size = Some(size);
        }

        self.app.window_event(event_loop, id, event);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.app.device_event(event_loop, id, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.catch_up(event_loop);
        self.app.about_to_wait(event_loop);

        if events::picture_in_picture().can_float() {
            keep_waking(event_loop);
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.app.suspended(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.app.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.app.memory_warning(event_loop);
    }
}
