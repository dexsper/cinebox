//! A Win32 power request: keeps the display on and the system awake.
//!
//! Used rather than `SetThreadExecutionState`, which binds the state to the
//! thread that set it.

#![expect(unsafe_code, reason = "wraps the Win32 power request API behind a safe guard")]

use std::io;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Power::{
    POWER_REQUEST_TYPE, PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired, PowerSetRequest,
};
use windows_sys::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows_sys::Win32::System::Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0};

const REQUESTS: [POWER_REQUEST_TYPE; 2] = [PowerRequestDisplayRequired, PowerRequestSystemRequired];

/// Holds the display on and the system out of sleep until dropped. Shows up
/// in `powercfg /requests` with the given reason.
#[derive(Debug)]
pub(crate) struct PowerRequest {
    handle: HANDLE,
}

// SAFETY: a power request handle is a kernel object handle, usable and
// closable from any thread.
unsafe impl Send for PowerRequest {}

impl PowerRequest {
    pub(crate) fn new(reason: &str) -> io::Result<Self> {
        let mut wide: Vec<u16> = reason.encode_utf16().chain([0]).collect();
        let context = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: REASON_CONTEXT_0 { SimpleReasonString: wide.as_mut_ptr() },
        };

        // SAFETY: `context` and the NUL-terminated `wide` it points to outlive
        // the call; the kernel copies the reason into the request.
        let handle = unsafe { PowerCreateRequest(&raw const context) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }

        // Owned from here, so an early return below closes the handle.
        let request = Self { handle };
        for kind in REQUESTS {
            // SAFETY: `request.handle` is a live power request handle.
            if unsafe { PowerSetRequest(request.handle, kind) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }

        Ok(request)
    }
}

impl Drop for PowerRequest {
    fn drop(&mut self) {
        // Closing the handle lifts every request set on it.
        // SAFETY: the handle is owned by `self` and closed exactly once.
        if unsafe { CloseHandle(self.handle) } == 0 {
            tracing::warn!(error = %io::Error::last_os_error(), "cannot close the power request");
        }
    }
}
