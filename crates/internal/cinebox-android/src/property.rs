//! Android system properties, which `adb shell setprop` changes without a rebuild.
#![expect(unsafe_code, reason = "reads a system property through bionic")]

use std::ffi::{CStr, c_char};

/// The most bytes bionic writes for a value, its NUL included.
const VALUE_BYTES: usize = libc::PROP_VALUE_MAX as usize;

/// `None` when the property is unset or empty.
#[must_use]
pub(crate) fn read(name: &CStr) -> Option<String> {
    let mut value = [0_u8; VALUE_BYTES];

    // SAFETY: `name` is NUL-terminated and `value` holds the `PROP_VALUE_MAX` bytes bionic may write.
    let length = unsafe { libc::__system_property_get(name.as_ptr(), value.as_mut_ptr().cast::<c_char>()) };
    if length <= 0 {
        return None;
    }

    let value = CStr::from_bytes_until_nul(&value).ok()?;

    Some(value.to_string_lossy().into_owned())
}
