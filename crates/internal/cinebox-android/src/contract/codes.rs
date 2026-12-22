//! The numbers the Java enums that implement `Coded` cross the boundary as.

use cinebox::platform::{Direction, MediaCommand, PictureInPicture, TextAction, TextPurpose, UiSound};
use cinebox_player::SEEK_SECS;
use jni::sys::jint;

/// Why playback stopped, as Java's `PlaybackFailure` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureKind {
    Unsupported,
    Network,
    /// Java's own message says more.
    Other,
}

/// Java's `TextPurpose`.
pub(crate) fn text_purpose(purpose: TextPurpose) -> jint {
    match purpose {
        TextPurpose::Text => 0,
        TextPurpose::Url => 1,
        TextPurpose::Secret => 2,
        TextPurpose::Verbatim => 3,
    }
}

/// Java's `TextAction`.
pub(crate) fn text_action(action: TextAction) -> jint {
    match action {
        TextAction::Done => 0,
        TextAction::Search => 1,
    }
}

/// Java's `UiSound`, and whether the key is held.
pub(crate) fn ui_sound(sound: UiSound) -> (jint, bool) {
    let UiSound::Navigate { direction, repeat } = sound else {
        return (0, false);
    };

    let code = match direction {
        Direction::Up => 1,
        Direction::Down => 2,
        Direction::Left => 3,
        Direction::Right => 4,
    };

    (code, repeat)
}

/// Java's `MediaCommand`; `seconds` is read only for a seek. `None` for a code this side does not know.
pub(crate) fn media_command(code: jint, seconds: f64) -> Option<MediaCommand> {
    let command = match code {
        0 => MediaCommand::Play,
        1 => MediaCommand::Pause,
        2 => MediaCommand::PlayPause,
        3 => MediaCommand::Stop,
        4 => MediaCommand::SeekTo(seconds),
        5 => MediaCommand::SeekBy(SEEK_SECS),
        6 => MediaCommand::SeekBy(-SEEK_SECS),
        7 => MediaCommand::Next,
        8 => MediaCommand::Previous,
        _ => return None,
    };

    Some(command)
}

/// Java's `PipState`; a code this side does not know counts as off.
pub(crate) fn picture_in_picture(code: jint) -> PictureInPicture {
    match code {
        1 => PictureInPicture::Ready,
        2 => PictureInPicture::Shown,
        _ => PictureInPicture::Off,
    }
}

/// Java's `PlaybackFailure`: `None` while playback has not failed. A code this side does not know is
/// [`FailureKind::Other`].
pub(crate) fn playback_failure(code: jint) -> Option<FailureKind> {
    match code {
        0 => None,
        1 => Some(FailureKind::Unsupported),
        2 => Some(FailureKind::Network),
        _ => Some(FailureKind::Other),
    }
}
