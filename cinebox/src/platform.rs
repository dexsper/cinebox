//! The seam between the shared app and the platform it runs on: what the
//! screen and input are like ([`Profile`]) and what the OS does for the app
//! ([`Device`]). Widgets ask for a capability, never for a platform, so the
//! desktop tests can drive the TV layout too.
//!
//! [`common`] holds what every platform shares, [`ui`] the glue to egui, and
//! each OS keeps its own [`Device`] in a module of its own.

mod common;
#[cfg(target_os = "linux")]
mod linux;
mod ui;
#[cfg(target_os = "windows")]
mod windows;

use std::fmt;
use std::sync::Arc;

use cinebox_core::Overscan;
use egui::{Context, Id, Margin};

use crate::theme;

pub(crate) use common::SessionPublisher;
pub use common::{
    Device, DeviceEvent, Direction, FieldText, MediaCommand, MediaSessionState, Navigation, NoDevice, Profile,
    SpeechEvent, SpeechRequest, TextAction, TextInputEvent, TextInputSpec, TextPurpose, UiSound, Viewing, Windowing,
};
pub(crate) use ui::{begin_frame, end_frame, take_input, text_input};

/// What a platform entry point hands the shared app.
#[derive(Clone)]
pub struct Host {
    pub profile: Profile,
    pub device: Arc<dyn Device>,
    /// The platform's own video player; `None` plays through libmpv in the
    /// window's GL context.
    pub player: Option<Arc<dyn cinebox_player::Player>>,
}

impl Host {
    #[must_use]
    pub fn desktop() -> Self {
        Self { profile: Profile::desktop(), device: desktop_device(), player: None }
    }
}

#[cfg(target_os = "linux")]
fn desktop_device() -> Arc<dyn Device> {
    Arc::new(linux::LinuxDevice::new())
}

#[cfg(target_os = "windows")]
fn desktop_device() -> Arc<dyn Device> {
    Arc::new(windows::WindowsDevice::default())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn desktop_device() -> Arc<dyn Device> {
    Arc::new(NoDevice)
}

impl fmt::Debug for Host {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Host")
            .field("profile", &self.profile)
            .field("player", &self.player.as_ref().map(|_| "platform"))
            .finish_non_exhaustive()
    }
}

fn profile_id() -> Id {
    Id::new("cinebox-platform-profile")
}

fn device_id() -> Id {
    Id::new("cinebox-platform-device")
}

fn overscan_id() -> Id {
    Id::new("cinebox-platform-overscan")
}

pub(crate) fn install(ctx: &Context, host: Host) {
    host.device.attach(ctx);
    ctx.data_mut(|data| {
        data.insert_temp(profile_id(), host.profile);
        data.insert_temp(device_id(), host.device);
    });
}

#[must_use]
pub(crate) fn profile(ctx: &Context) -> Profile {
    let profile = ctx.data(|data| data.get_temp::<Profile>(profile_id()));
    profile.unwrap_or_default()
}

#[must_use]
pub(crate) fn device(ctx: &Context) -> Arc<dyn Device> {
    let device = ctx.data(|data| data.get_temp::<Arc<dyn Device>>(device_id()));
    device.unwrap_or_else(|| Arc::new(NoDevice))
}

/// The user's calibration of how much the screen crops off.
pub(crate) fn set_overscan(ctx: &Context, overscan: Overscan) {
    ctx.data_mut(|data| data.insert_temp(overscan_id(), overscan));
}

/// Kept clear of controls along the screen edges; backgrounds still reach them.
#[must_use]
pub(crate) fn edge_inset(ctx: &Context) -> Margin {
    if !profile(ctx).overscan {
        return Margin::ZERO;
    }

    let overscan = ctx.data(|data| data.get_temp::<Overscan>(overscan_id()));
    let share = overscan.unwrap_or_default().fraction();
    let cropped = ctx.content_rect().size() * share;

    Margin::symmetric(theme::round_i8(cropped.x), theme::round_i8(cropped.y))
}
