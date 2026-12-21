//! Outgoing HTTP via `cinebox_net::send_resilient`, and the InnerTube clients the requests pose as.

use std::time::Duration;

use cinebox_net::NetConfig;
use serde::de::DeserializeOwned;

use crate::error::{Error, into_request};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

const TIZEN_USER_AGENT: &str = concat!(
    "Mozilla/5.0 (SMART-TV; Linux; Tizen 2.4.0) AppleWebKit/538.1 ",
    "(KHTML, like Gecko) Version/2.4.0 TV Safari/538.1",
);

/// An InnerTube client as yt-dlp `INNERTUBE_CLIENTS` describes it. An empty device or OS field is left out of the
/// request.
#[derive(Debug)]
pub(crate) struct Client {
    pub name: &'static str,

    /// `X-YouTube-Client-Name`.
    pub id: &'static str,

    pub version: &'static str,

    pub device_make: &'static str,

    pub device_model: &'static str,

    pub os_name: &'static str,

    pub os_version: &'static str,

    pub user_agent: &'static str,

    /// How long googlevideo may refuse a fresh media url of this client before it starts serving it.
    pub warmup: Duration,
}

/// yt-dlp `visionos`: plain media URLs without player JS or a PO token.
pub(crate) const VISIONOS: Client = Client {
    name: "VISIONOS",
    id: "101",
    version: "1.02",
    device_make: "Apple",
    device_model: "RealityDevice17,1",
    os_name: "visionOS",
    os_version: "26.5.23O471",
    user_agent: concat!(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 ",
        "(KHTML, like Gecko) Version/26.0 Safari/605.1.15",
    ),
    warmup: Duration::ZERO,
};

/// yt-dlp `tv_simply`: TV player URLs that googlevideo serves at once. yt-dlp marks it as wanting a PO token,
/// which YouTube does not check yet.
pub(crate) const TV_SIMPLY: Client = Client {
    name: "TVHTML5_SIMPLY",
    id: "75",
    version: "1.0",
    device_make: "",
    device_model: "",
    os_name: "",
    os_version: "",
    user_agent: TIZEN_USER_AGENT,
    warmup: Duration::ZERO,
};

/// yt-dlp `tv_samsung`: TV player URLs that googlevideo refuses with 403 for 3 to 6 seconds, then serves.
pub(crate) const TV_SAMSUNG: Client = Client {
    name: "TVHTML5",
    id: "7",
    version: "5.20260707",
    device_make: "Samsung",
    device_model: "UKS9800",
    os_name: "Tizen",
    os_version: "2.4.0",
    user_agent: TIZEN_USER_AGENT,
    warmup: Duration::from_secs(8),
};

pub(crate) async fn send<F>(net: &NetConfig, client: &Client, build: F) -> Result<reqwest::Response, Error>
where
    F: Fn(&reqwest::Client) -> reqwest::RequestBuilder,
{
    cinebox_net::send_resilient(net, CONNECT_TIMEOUT, Some(client.user_agent), build).await.map_err(into_request)
}

pub(crate) async fn send_text<F>(net: &NetConfig, client: &Client, build: F) -> Result<String, Error>
where
    F: Fn(&reqwest::Client) -> reqwest::RequestBuilder,
{
    let response = send(net, client, build).await?;

    check_status(response.status())?;

    response.text().await.map_err(into_request)
}

pub(crate) async fn send_json<T, F>(net: &NetConfig, client: &Client, build: F) -> Result<T, Error>
where
    T: DeserializeOwned,
    F: Fn(&reqwest::Client) -> reqwest::RequestBuilder,
{
    let response = send(net, client, build).await?;

    check_status(response.status())?;

    // Read first and parse apart, so that a body that is not the expected JSON is `Error::Json`, not a network error.
    let body = response.bytes().await.map_err(into_request)?;

    Ok(serde_json::from_slice(&body)?)
}

fn check_status(status: reqwest::StatusCode) -> Result<(), Error> {
    if status.is_success() {
        return Ok(());
    }

    Err(Error::Http(status.as_u16()))
}
