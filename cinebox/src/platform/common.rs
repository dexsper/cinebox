//! What every platform shares: the [`Device`] contract and the [`Profile`] of
//! the screen and input.

mod device;
mod media_session;
mod profile;

pub use device::{
    Device, DeviceEvent, Direction, EdgePixels, FieldText, FilePick, FileRequest, MediaCommand, MediaSessionState,
    NoDevice, Orientation, PictureInPicture, SpeechEvent, SpeechRequest, TextAction, TextInputEvent, TextInputSpec,
    TextPurpose, UiSound,
};
pub(crate) use media_session::SessionPublisher;
pub use profile::{Navigation, Profile, Viewing, Windowing};
