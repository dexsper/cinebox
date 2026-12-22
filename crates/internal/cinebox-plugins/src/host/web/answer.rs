use std::fmt;

use cinebox_net::GuardedError;
use futures_util::StreamExt;
use reqwest::Response;

use super::FetchError;
use super::hop::Hop;
use crate::MEBIBYTE;

/// Counted after decompression, so a small archive cannot unpack into gigabytes.
pub(super) const MAX_BODY_BYTES: usize = 16 * MEBIBYTE;

pub(crate) struct FetchAnswer {
    pub(crate) status: u16,
    pub(crate) status_text: String,
    pub(crate) url: String,
    pub(crate) is_redirected: bool,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl FetchAnswer {
    pub(super) async fn read(hop: Hop, response: Response) -> Result<Self, FetchError> {
        let status = response.status();
        let headers = response.headers().iter().map(|(name, value)| {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            (name.to_string(), value)
        });

        Ok(Self {
            status: status.as_u16(),
            status_text: status.canonical_reason().unwrap_or_default().to_owned(),
            url: hop.url.into(),
            is_redirected: hop.is_redirected,
            headers: headers.collect(),
            body: read_body(response).await?,
        })
    }
}

impl fmt::Debug for FetchAnswer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Cookies are in the headers, and a token may be in the url or in the body.
        formatter.debug_struct("FetchAnswer").field("status", &self.status).finish_non_exhaustive()
    }
}

async fn read_body(response: Response) -> Result<Vec<u8>, FetchError> {
    let mut body = Vec::new();
    let mut chunks = response.bytes_stream();

    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|error| FetchError::Network(GuardedError::Request(error.without_url())))?;

        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(FetchError::TooBig);
        }

        body.extend_from_slice(&chunk);
    }

    Ok(body)
}
