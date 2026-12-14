//! Seek step and clock formatting for the in-window player.

/// One relative seek: an arrow key, a double tap, a remote's skip.
pub const SEEK_SECS: f64 = 10.0;

/// `h:mm:ss` or `m:ss` from a playback position.
#[must_use]
pub fn format_clock(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return String::from("0:00");
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "`secs` is finite and not negative above, and `as` saturates a position past `u64`"
    )]
    let total = secs.round() as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;

    if hours == 0 {
        return format!("{minutes}:{seconds:02}");
    }

    format!("{hours}:{minutes:02}:{seconds:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats() {
        assert_eq!(format_clock(0.0), "0:00");
        assert_eq!(format_clock(65.4), "1:05");
        assert_eq!(format_clock(3661.0), "1:01:01");
    }

    #[test]
    fn clock_survives_nan_infinity_and_negative() {
        assert_eq!(format_clock(f64::NAN), "0:00");
        assert_eq!(format_clock(f64::INFINITY), "0:00");
        assert_eq!(format_clock(f64::NEG_INFINITY), "0:00");
        assert_eq!(format_clock(-5.0), "0:00");
    }
}
