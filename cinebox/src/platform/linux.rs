//! What the Linux desktop does for the app.

mod idle_inhibit;

use super::file_dialog::FileDialog;
use super::{Device, DeviceEvent, FileRequest};
use idle_inhibit::IdleInhibit;

#[derive(Debug)]
pub(crate) struct LinuxDevice {
    idle: IdleInhibit,
    files: FileDialog,
}

impl LinuxDevice {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self { idle: IdleInhibit::spawn(), files: FileDialog::default() }
    }
}

impl Device for LinuxDevice {
    fn keep_screen_on(&self, on: bool) {
        self.idle.set(on);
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
