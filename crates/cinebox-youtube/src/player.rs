//! The TV player build: its id from the `/tv` page and its JavaScript.

use cinebox_net::NetConfig;

use crate::error::Error;
use crate::http::{REQUEST_TIMEOUT, TV_SAMSUNG, send_text};
use crate::jsc::PlayerId;

const PLAYER_PATH: &str = "/s/player/";
/// yt-dlp forces the `tv` variant for 5-digit signature timestamps (`_DEFAULT_PLAYER_JS_VARIANT_BY_STS_SUFFIX`).
const TV_PLAYER_FILE: &str = "/tv-player-ias.vflset/tv-player-ias.js";

/// The player the `/tv` page loads now.
pub(crate) async fn fetch_player_id(origin: &str, net: &NetConfig) -> Result<PlayerId, Error> {
    tracing::debug!("youtube tv page");

    let url = format!("{}/tv", origin.trim_end_matches('/'));
    let html = send_text(net, &TV_SAMSUNG, |client| client.get(&url).timeout(REQUEST_TIMEOUT)).await?;

    player_id_in(&html).ok_or(Error::NoPlayer)
}

pub(crate) async fn fetch_player_js(origin: &str, id: &PlayerId, net: &NetConfig) -> Result<String, Error> {
    tracing::debug!(player = id.as_str(), "youtube player download");

    let url = format!("{}{PLAYER_PATH}{}{TV_PLAYER_FILE}", origin.trim_end_matches('/'), id.as_str());

    send_text(net, &TV_SAMSUNG, |client| client.get(&url).timeout(REQUEST_TIMEOUT)).await
}

/// The id in the first `/s/player/<id>/` of the page.
fn player_id_in(html: &str) -> Option<PlayerId> {
    let (_, rest) = html.split_once(PLAYER_PATH)?;
    let (id, _) = rest.split_once('/')?;

    PlayerId::parse(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_player_id() {
        let html = r#"{"jsUrl":"/s/player/32ecd6ef/tv-player-ias.vflset/tv-player-ias.js"}"#;

        assert_eq!(player_id_in(html), PlayerId::parse("32ecd6ef"));
    }

    #[test]
    fn rejects_a_path_like_id() {
        assert_eq!(player_id_in(r#""/s/player/..%2F../x.js""#), None);
    }
}
