//! What the Windows desktop does for the app.
//!
//! The screen is kept on here and not by libmpv: its `stop-screensaver` lives
//! in the video outputs that own a window, and `vo=libmpv` has none.

mod power_request;

use std::sync::{Mutex, PoisonError};

use super::file_dialog::FileDialog;
use super::{Device, DeviceEvent, FileRequest};
use power_request::PowerRequest;

const REASON: &str = "Playing a video";

#[derive(Debug, Default)]
pub(crate) struct WindowsDevice {
    /// `Some` while playback holds the display on; dropping it lets go.
    awake: Mutex<Option<PowerRequest>>,

    files: FileDialog,
}

impl Device for WindowsDevice {
    fn keep_screen_on(&self, on: bool) {
        // A panic mid-update leaves either a live request or none, both valid.
        let mut awake = self.awake.lock().unwrap_or_else(PoisonError::into_inner);
        if on == awake.is_some() {
            return;
        }

        if !on {
            *awake = None;
            return;
        }

        match PowerRequest::new(REASON) {
            Ok(request) => *awake = Some(request),
            Err(error) => tracing::warn!(%error, "cannot keep the screen on during playback"),
        }
    }

    fn can_pick_file(&self) -> bool {
        true
    }

    fn pick_file(&self, request: &FileRequest) {
        self.files.open(request);
    }

    fn poll_event(&self) -> Option<DeviceEvent> {
        self.files.take().map(DeviceEvent::File)
    }
}
