//! Failures from YouTube extraction.

use crate::jsc::JsError;

/// Library error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid youtube url")]
    InvalidUrl,

    #[error("youtube request failed")]
    Request(#[source] reqwest::Error),

    #[error("youtube returned HTTP {0}")]
    Http(u16),

    #[error("youtube returned unexpected json")]
    Json(#[from] serde_json::Error),

    /// The player answer was not `OK`: removed, private, age or region restricted.
    #[error("video is unplayable")]
    Unplayable,

    #[error("no playable formats")]
    NoFormats,

    /// googlevideo refused the media url of every client tried, with this HTTP status.
    #[error("youtube refused the media url with HTTP {0}")]
    Rejected(u16),

    #[error("player javascript url is missing")]
    NoPlayer,

    #[error("signature cipher is missing fields")]
    BadCipher,

    #[error("youtube player javascript failed")]
    Js(#[from] JsError),
}

/// Log a failed request and wrap it with its url removed, so that no media url reaches logs or the screen.
pub(crate) fn into_request(error: reqwest::Error) -> Error {
    let error = error.without_url();

    tracing::warn!(
        %error,
        connect = error.is_connect(),
        timeout = error.is_timeout(),
        status = ?error.status(),
        "youtube request failed"
    );

    Error::Request(error)
}
