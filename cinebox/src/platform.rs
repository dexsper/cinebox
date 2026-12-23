//! The seam between the shared app and the platform it runs on: what the
//! screen and input are like ([`Profile`]) and what the OS does for the app
//! ([`Device`]). Widgets ask for a capability, never for a platform, so the
//! desktop tests can drive the TV layout too.
//!
//! [`common`] holds what every platform shares, [`ui`] the glue to egui, and
//! each OS keeps its own [`Device`] in a module of its own.

mod common;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod file_dialog;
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

pub use crate::theme::fonts::FontFiles;
pub(crate) use common::SessionPublisher;
pub use common::{
    Device, DeviceEvent, Direction, EdgePixels, FieldText, FilePick, FileRequest, MediaCommand, MediaSessionState,
    Navigation, NoDevice, Orientation, PictureInPicture, Profile, SpeechEvent, SpeechRequest, TextAction,
    TextInputEvent, TextInputSpec, TextPurpose, UiSound, Viewing, Windowing,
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
    pub fonts: FontFiles,
}

impl Host {
    #[cfg(not(target_os = "android"))]
    #[must_use]
    pub fn desktop() -> Self {
        Self { profile: Profile::desktop(), device: desktop_device(), player: None, fonts: FontFiles::embedded() }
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

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android")))]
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

fn system_inset_id() -> Id {
    Id::new("cinebox-platform-system-inset")
}

fn keyboard_inset_id() -> Id {
    Id::new("cinebox-platform-keyboard-inset")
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

/// For a profile with `arrow_keys`, which switch it between pointer and directional navigation.
pub(crate) fn set_navigation(ctx: &Context, navigation: Navigation) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Profile>(profile_id()).navigation = navigation);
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

/// Once a frame, so that [`edge_inset`] does not ask the device on every call.
fn take_covered_edges(ctx: &Context) {
    let covered = device(ctx).covered_edges();
    let pixels_per_point = ctx.pixels_per_point();
    let to_points = |pixels: u16| theme::round_i8(f32::from(pixels) / pixels_per_point);
    let system = Margin {
        left: to_points(covered.left),
        right: to_points(covered.right),
        top: to_points(covered.top),
        bottom: to_points(covered.bottom),
    };

    let keyboard = KeyboardInset(f32::from(device(ctx).keyboard_height()) / pixels_per_point);

    ctx.data_mut(|data| {
        data.insert_temp(system_inset_id(), system);
        data.insert_temp(keyboard_inset_id(), keyboard);
    });
}

#[derive(Clone, Copy, Default)]
struct KeyboardInset(f32);

/// Points the on-screen keyboard covers at the window's bottom; 0 while it is
/// hidden and on platforms without one.
#[must_use]
pub(crate) fn keyboard_inset(ctx: &Context) -> f32 {
    let inset = ctx.data(|data| data.get_temp::<KeyboardInset>(keyboard_inset_id()));
    inset.unwrap_or_default().0
}

/// Narrower than this, a handheld lays its screens out in one column.
const NARROW_W: f32 = 600.0;
/// Shorter than this, a handheld keeps every point of height for content.
const SHORT_H: f32 = 480.0;

/// A small handheld screen, which gets layouts of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Compact {
    /// A phone upright: one column, navigation along the bottom.
    Narrow,
    /// A phone on its side: little height, navigation along the side.
    Short,
}

/// `None` on the TV, the desktop and a large tablet: their layouts stay as
/// they are. Read each frame, so turning the device lays the screen out anew.
#[must_use]
pub(crate) fn compact(ctx: &Context) -> Option<Compact> {
    if !profile(ctx).is_handheld() {
        return None;
    }

    let size = ctx.content_rect().size();
    if size.x < NARROW_W {
        return Some(Compact::Narrow);
    }

    if size.y < SHORT_H {
        return Some(Compact::Short);
    }

    None
}

/// Kept clear of controls along the screen edges: TV overscan, system bars,
/// a display cutout. Backgrounds still reach them.
#[must_use]
pub(crate) fn edge_inset(ctx: &Context) -> Margin {
    let system = ctx.data(|data| data.get_temp::<Margin>(system_inset_id())).unwrap_or(Margin::ZERO);
    if !profile(ctx).overscan {
        return system;
    }

    let overscan = ctx.data(|data| data.get_temp::<Overscan>(overscan_id()));
    let share = overscan.unwrap_or_default().fraction();
    let cropped = ctx.content_rect().size() * share;
    let cropped_x = theme::round_i8(cropped.x);
    let cropped_y = theme::round_i8(cropped.y);

    Margin {
        left: system.left.max(cropped_x),
        right: system.right.max(cropped_x),
        top: system.top.max(cropped_y),
        bottom: system.bottom.max(cropped_y),
    }
}
