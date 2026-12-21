//! InnerTube `player` resolve: the VISIONOS client first, then the TV clients with challenges the player JS solves.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use cinebox_net::NetConfig;
use serde::Serialize;

use crate::challenge::LockedUrl;
use crate::error::Error;
use crate::formats::{Choice, MediaUrl, PlayerResponse, pick};
use crate::http::{Client, REQUEST_TIMEOUT, TV_SAMSUNG, TV_SIMPLY, VISIONOS, send, send_json, send_text};
use crate::id::VideoId;
use crate::jsc::{JsWorker, PlayerCache, PlayerId};
use crate::player::{fetch_player_id, fetch_player_js};

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Pause between probes of a url that googlevideo does not serve yet.
const PROBE_INTERVAL: Duration = Duration::from_millis(500);
/// How long the player id from `/tv` is trusted before the page is read again.
const PLAYER_ID_TTL: Duration = Duration::from_mins(30);
const VISITOR_DATA_KEY: &str = r#""VISITOR_DATA":""#;

/// Media URLs plus the user agent they were issued for, as libmpv header lines.
#[derive(Debug, Clone, PartialEq)]
pub struct Playback {
    pub video_url: String,

    /// `None` when `video_url` is muxed and carries the audio.
    pub audio_url: Option<String>,

    pub http_header_fields: Vec<String>,

    pub title: Option<String>,

    /// Seconds.
    pub duration: Option<f64>,
}

/// Turns video ids into media URLs. One per app: it keeps the TV player's solvers loaded between calls.
pub struct Resolver {
    origin: String,
    cache: Option<Arc<dyn PlayerCache>>,
    worker: OnceLock<JsWorker>,
    known_player: Mutex<Option<KnownPlayer>>,
}

struct KnownPlayer {
    id: PlayerId,
    checked_at: Instant,
}

/// What one InnerTube `player` request asks for, whichever client sends it.
#[derive(Clone, Copy)]
struct PlayerRequest<'a> {
    id: &'a VideoId,
    visitor_data: Option<&'a str>,
    signature_timestamp: Option<u32>,
}

/// Playable urls: `audio` is `None` for a muxed format.
struct MediaUrls {
    video: String,
    audio: Option<String>,
}

impl Resolver {
    /// `origin` is `https://www.youtube.com` in production and a mock server in tests. `cache` keeps preprocessed
    /// players across runs.
    #[must_use]
    pub fn new(origin: impl Into<String>, cache: Option<Arc<dyn PlayerCache>>) -> Self {
        let origin = origin.into().trim_end_matches('/').to_owned();

        Self { origin, cache, worker: OnceLock::new(), known_player: Mutex::new(None) }
    }

    /// Media URLs that googlevideo has been seen to serve: from VISIONOS, else from `TVHTML5_SIMPLY`, else from
    /// `tv_samsung` once its warm-up pause is over. A client is passed over only for what another client may not
    /// share (see [`is_refused_by_client`]); a network or player failure ends the resolve.
    ///
    /// # Errors
    ///
    /// HTTP or playability failures, no usable format, a player the JS solvers fail on, or `Error::Rejected` when
    /// googlevideo refused every client.
    pub async fn resolve(&self, id: &VideoId, net: &NetConfig) -> Result<Playback, Error> {
        tracing::debug!(id = id.as_str(), "youtube resolve");

        let visitor_data = fetch_visitor_data(&self.origin, id, net).await?;
        let request = PlayerRequest { id, visitor_data: visitor_data.as_deref(), signature_timestamp: None };

        // Straight to the TV clients, not VISIONOS again with fresh visitor data: measured, the retry costs 1.1 to
        // 1.6 s and asks the client that just failed, while `TVHTML5_SIMPLY` answers in 0.35 to 0.7 s once its
        // player is loaded, and plays videos VISIONOS calls unplayable.
        let error = match self.visionos(request, net).await {
            Err(error) if is_refused_by_client(&error) => error,
            other => return other,
        };

        tracing::warn!(id = id.as_str(), %error, "youtube visionos failed, trying the tv clients");

        self.tv(request, net).await
    }

    async fn visionos(&self, request: PlayerRequest<'_>, net: &NetConfig) -> Result<Playback, Error> {
        let player = fetch_player(&self.origin, &VISIONOS, request, net).await?;
        let streams = player.streams();
        let plain: Vec<_> = streams.into_iter().filter(|stream| matches!(stream.url, MediaUrl::Plain(_))).collect();
        let urls = plain_urls(pick(&plain)?)?;

        ensure_reachable(net, &VISIONOS, &urls).await?;

        Ok(playback(&player, &VISIONOS, urls))
    }

    async fn tv(&self, request: PlayerRequest<'_>, net: &NetConfig) -> Result<Playback, Error> {
        let player_id = self.player_id(net).await?;
        let signature_timestamp = self.load_player(&player_id, net).await?;
        let request = PlayerRequest { signature_timestamp: Some(signature_timestamp), ..request };

        let error = match self.tv_client(&TV_SIMPLY, request, &player_id, net).await {
            Err(error) if is_refused_by_client(&error) => error,
            other => return other,
        };

        tracing::warn!(id = request.id.as_str(), %error, "youtube tv_simply failed, trying tv_samsung");

        let result = self.tv_client(&TV_SAMSUNG, request, &player_id, net).await;

        // Both refused: the player may have changed under the cached id, so `/tv` is read again next time.
        if matches!(result, Err(Error::Rejected(_))) {
            self.forget_player();
        }

        result
    }

    async fn tv_client(
        &self,
        client: &Client,
        request: PlayerRequest<'_>,
        player_id: &PlayerId,
        net: &NetConfig,
    ) -> Result<Playback, Error> {
        let player = fetch_player(&self.origin, client, request, net).await?;
        let streams = player.streams();
        let urls = self.unlock(player_id, pick(&streams)?).await?;

        ensure_reachable(net, client, &urls).await?;

        Ok(playback(&player, client, urls))
    }

    async fn player_id(&self, net: &NetConfig) -> Result<PlayerId, Error> {
        if let Some(id) = self.fresh_player_id() {
            return Ok(id);
        }

        let id = fetch_player_id(&self.origin, net).await?;
        let known = KnownPlayer { id: id.clone(), checked_at: Instant::now() };

        *self.known_player() = Some(known);

        Ok(id)
    }

    fn fresh_player_id(&self) -> Option<PlayerId> {
        let known = self.known_player();
        let known = known.as_ref().filter(|known| known.checked_at.elapsed() < PLAYER_ID_TTL)?;

        Some(known.id.clone())
    }

    fn forget_player(&self) {
        *self.known_player() = None;
    }

    fn known_player(&self) -> MutexGuard<'_, Option<KnownPlayer>> {
        // The guarded value is only ever replaced whole, so a panic elsewhere cannot leave it half written.
        self.known_player.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The player's signature timestamp once its solvers are loaded, downloading it only when no cache has it.
    async fn load_player(&self, id: &PlayerId, net: &NetConfig) -> Result<u32, Error> {
        let prepared_id = id.clone();
        let prepared = self.worker().run(move |players| Ok(players.prepare(&prepared_id))).await?;

        if let Some(signature_timestamp) = prepared {
            return Ok(signature_timestamp);
        }

        let player_js = fetch_player_js(&self.origin, id, net).await?;
        let loaded_id = id.clone();

        Ok(self.worker().run(move |players| players.load(&loaded_id, &player_js)).await?)
    }

    async fn unlock(&self, player_id: &PlayerId, choice: Choice<'_>) -> Result<MediaUrls, Error> {
        let video = LockedUrl::parse(choice.video)?;
        let audio = choice.audio.map(LockedUrl::parse).transpose()?;
        let audio_challenges = audio.iter().flat_map(LockedUrl::challenges);
        let challenges: Vec<_> = video.challenges().into_iter().chain(audio_challenges).collect();
        let solved_id = player_id.clone();
        let answers = self.worker().run(move |players| players.solve(&solved_id, &challenges)).await?;
        let mut answers = answers.into_iter();
        let video = video.unlock(&mut answers)?;
        let audio = audio.map(|audio| audio.unlock(&mut answers)).transpose()?;

        Ok(MediaUrls { video, audio })
    }

    fn worker(&self) -> &JsWorker {
        self.worker.get_or_init(|| JsWorker::spawn(self.cache.clone()))
    }
}

impl fmt::Debug for Resolver {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Resolver")
            .field("origin", &self.origin)
            .field("has_cache", &self.cache.is_some())
            .field("worker", &self.worker.get())
            .finish_non_exhaustive()
    }
}

/// What one client gets and another may not: googlevideo refusing its urls, or a player answer without playable
/// formats, which VISIONOS gives for videos the TV clients play.
fn is_refused_by_client(error: &Error) -> bool {
    matches!(error, Error::Rejected(_) | Error::Unplayable | Error::NoFormats)
}

fn plain_urls(choice: Choice<'_>) -> Result<MediaUrls, Error> {
    let plain = |media: MediaUrl<'_>| match media {
        MediaUrl::Plain(url) => Ok(url.to_owned()),
        MediaUrl::Ciphered(_) => Err(Error::NoFormats),
    };
    let audio = choice.audio.map(plain).transpose()?;

    Ok(MediaUrls { video: plain(choice.video)?, audio })
}

fn playback(player: &PlayerResponse, client: &Client, urls: MediaUrls) -> Playback {
    let meta = player.meta();
    let http_header_fields = vec![format!("User-Agent: {}", client.user_agent)];

    Playback {
        video_url: urls.video,
        audio_url: urls.audio,
        http_header_fields,
        title: meta.title,
        duration: meta.duration,
    }
}

async fn fetch_visitor_data(origin: &str, id: &VideoId, net: &NetConfig) -> Result<Option<String>, Error> {
    tracing::debug!(id = id.as_str(), "youtube watch page");

    let url = format!("{origin}/watch?v={}&bpctr=9999999999&has_verified=1", id.as_str());
    let html = send_text(net, &VISIONOS, |http| http.get(&url).timeout(REQUEST_TIMEOUT)).await?;

    Ok(visitor_data(&html).map(str::to_owned))
}

/// Player JSON that passed the playability check.
async fn fetch_player(
    origin: &str,
    client: &Client,
    request: PlayerRequest<'_>,
    net: &NetConfig,
) -> Result<PlayerResponse, Error> {
    let has_visitor = request.visitor_data.is_some();

    tracing::debug!(id = request.id.as_str(), client = client.name, has_visitor, "youtube innertube");

    let api_url = format!("{origin}/youtubei/v1/player?prettyPrint=false");
    let body = player_body(client, request);
    let player: PlayerResponse = send_json(net, client, |http| {
        let builder = http
            .post(&api_url)
            .timeout(REQUEST_TIMEOUT)
            .header("Origin", origin)
            .header("X-YouTube-Client-Name", client.id)
            .header("X-YouTube-Client-Version", client.version)
            .json(&body);

        let Some(visitor_data) = request.visitor_data else { return builder };

        builder.header("X-Goog-Visitor-Id", visitor_data)
    })
    .await?;

    player.ensure_playable()?;

    Ok(player)
}

async fn ensure_reachable(net: &NetConfig, client: &Client, urls: &MediaUrls) -> Result<(), Error> {
    let video = probe_until_served(net, client, &urls.video);
    let Some(audio_url) = urls.audio.as_deref() else { return video.await };

    futures_util::future::try_join(video, probe_until_served(net, client, audio_url)).await?;

    Ok(())
}

/// Probe again while googlevideo refuses the url and the client's warm-up pause may still be running.
async fn probe_until_served(net: &NetConfig, client: &Client, url: &str) -> Result<(), Error> {
    let started_at = Instant::now();

    loop {
        let status = match probe(net, client, url).await {
            Err(Error::Rejected(status)) => status,
            other => return other,
        };
        let next_probe_after = started_at.elapsed() + PROBE_INTERVAL;

        if next_probe_after > client.warmup {
            return Err(Error::Rejected(status));
        }

        tokio::time::sleep(PROBE_INTERVAL).await;
    }
}

/// The player's own first read, `bytes=0-`, then the file's last byte: googlevideo has served one byte of a url and
/// refused the open range, or served the first minute and refused the rest, and which clients it caps keeps changing.
async fn probe(net: &NetConfig, client: &Client, url: &str) -> Result<(), Error> {
    let size = probe_range(net, client, url, "bytes=0-").await?;
    let Some(last) = size.and_then(|size| size.checked_sub(1)).filter(|last| *last > 0) else { return Ok(()) };

    probe_range(net, client, url, &format!("bytes={last}-{last}")).await?;

    Ok(())
}

/// The whole file's size when googlevideo serves `range`, if its headers tell it; the body is left unread.
async fn probe_range(net: &NetConfig, client: &Client, url: &str, range: &str) -> Result<Option<u64>, Error> {
    let response = send(net, client, |http| http.get(url).timeout(PROBE_TIMEOUT).header("Range", range)).await?;
    let status = response.status();

    if !status.is_success() {
        return Err(Error::Rejected(status.as_u16()));
    }

    Ok(file_size(&response))
}

/// The total after `/` in `Content-Range`, or the length of a whole-file answer.
fn file_size(response: &reqwest::Response) -> Option<u64> {
    let header = |name| response.headers().get(name)?.to_str().ok();

    if let Some(range) = header(reqwest::header::CONTENT_RANGE) {
        return range.rsplit_once('/')?.1.parse().ok();
    }

    header(reqwest::header::CONTENT_LENGTH)?.parse().ok()
}

fn visitor_data(html: &str) -> Option<&str> {
    let (_, rest) = html.split_once(VISITOR_DATA_KEY)?;
    let (value, _) = rest.split_once('"')?;

    Some(value).filter(|value| !value.is_empty())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayerBody<'a> {
    context: InnertubeContext<'a>,
    video_id: &'a str,
    playback_context: PlaybackContext,
    content_check_ok: bool,
    racy_check_ok: bool,
}

#[derive(Serialize)]
struct InnertubeContext<'a> {
    client: InnertubeClient<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InnertubeClient<'a> {
    client_name: &'static str,
    client_version: &'static str,
    #[serde(skip_serializing_if = "str::is_empty")]
    device_make: &'static str,
    #[serde(skip_serializing_if = "str::is_empty")]
    device_model: &'static str,
    user_agent: &'static str,
    #[serde(skip_serializing_if = "str::is_empty")]
    os_name: &'static str,
    #[serde(skip_serializing_if = "str::is_empty")]
    os_version: &'static str,
    hl: &'static str,
    time_zone: &'static str,
    utc_offset_minutes: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    visitor_data: Option<&'a str>,
}

#[derive(Serialize)]
struct PlaybackContext {
    #[serde(rename = "contentPlaybackContext")]
    content: ContentPlayback,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentPlayback {
    html5_preference: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    signature_timestamp: Option<u32>,
}

fn player_body<'a>(client: &Client, request: PlayerRequest<'a>) -> PlayerBody<'a> {
    let content =
        ContentPlayback { html5_preference: "HTML5_PREF_WANTS", signature_timestamp: request.signature_timestamp };
    let client = InnertubeClient {
        client_name: client.name,
        client_version: client.version,
        device_make: client.device_make,
        device_model: client.device_model,
        user_agent: client.user_agent,
        os_name: client.os_name,
        os_version: client.os_version,
        hl: "en",
        time_zone: "UTC",
        utc_offset_minutes: 0,
        visitor_data: request.visitor_data,
    };

    PlayerBody {
        context: InnertubeContext { client },
        video_id: request.id.as_str(),
        playback_context: PlaybackContext { content },
        content_check_ok: true,
        racy_check_ok: true,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use httpmock::prelude::*;

    use super::*;
    use crate::jsc::CachedPlayer;

    const VID: &str = "abcdefghijk";
    const VISITOR: &str = "CgtWaXNpdG9yRGF0YQ%3D%3D";
    const PLAYER_ID: &str = "abcd1234";
    const PLAYER_JS_PATH: &str = "/s/player/abcd1234/tv-player-ias.vflset/tv-player-ias.js";

    /// A player shaped like YouTube's: the `n` solver reverses, the `sig` solver upper-cases.
    const PLAYER_JS: &str = r#"(function(){'use strict';
var P=function(a,b,c){this.p={};this.s=c};
P.prototype.set=function(k,v){this.p[k]=v};
P.prototype.get=function(k){return k==="s"?this.s:this.p[k]};
P.prototype.clone=function(){};
P.prototype.solve=function(){if(this.p.n)this.p.n=this.p.n.split("").reverse().join("");if(this.s)this.s=this.s.toUpperCase()};
var U=function(a,b,c){var d=new P(a,b,c);d.set("alr","yes");return d};
var cfg={signatureTimestamp:20802};
startPlayer();
}).call(this);"#;

    #[derive(Default)]
    struct MemoryCache {
        players: Mutex<HashMap<String, CachedPlayer>>,
    }

    impl PlayerCache for MemoryCache {
        fn load(&self, key: &str) -> Option<CachedPlayer> {
            self.players.lock().unwrap().get(key).cloned()
        }

        fn save(&self, key: &str, player: &CachedPlayer) {
            self.players.lock().unwrap().insert(key.to_owned(), player.clone());
        }
    }

    fn net() -> NetConfig {
        NetConfig::direct()
    }

    fn id() -> VideoId {
        VideoId::parse(VID).unwrap()
    }

    fn muxed_json(url: &str) -> serde_json::Value {
        serde_json::json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "title": "Trailer", "lengthSeconds": "120" },
            "streamingData": {
                "formats": [{
                    "itag": 18,
                    "url": url,
                    "mimeType": "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
                    "bitrate": 500_000,
                    "width": 640,
                    "height": 360
                }]
            }
        })
    }

    fn unplayable_json() -> serde_json::Value {
        serde_json::json!({ "playabilityStatus": { "status": "UNPLAYABLE" } })
    }

    fn adaptive_json(server: &MockServer) -> serde_json::Value {
        serde_json::json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 137,
                        "url": server.url("/video"),
                        "mimeType": "video/mp4; codecs=\"avc1.640028\"",
                        "bitrate": 2_000_000,
                        "width": 1920,
                        "height": 1080
                    },
                    {
                        "itag": 140,
                        "url": server.url("/audio"),
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 128_000,
                        "audioQuality": "AUDIO_QUALITY_MEDIUM"
                    }
                ]
            }
        })
    }

    /// A TV answer: video with a plain url and an `n`, audio behind a `signatureCipher`, both under `/<prefix>`.
    fn tv_json(server: &MockServer, prefix: &str) -> serde_json::Value {
        let audio_url = server.url(format!("/{prefix}/audio?n=xyz"));
        let encoded: String = url::form_urlencoded::byte_serialize(audio_url.as_bytes()).collect();

        serde_json::json!({
            "playabilityStatus": { "status": "OK" },
            "videoDetails": { "title": "Trailer" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "itag": 137,
                        "url": server.url(format!("/{prefix}/video?n=abc")),
                        "mimeType": "video/mp4; codecs=\"avc1.640028\"",
                        "bitrate": 2_000_000,
                        "height": 1080
                    },
                    {
                        "itag": 140,
                        "signatureCipher": format!("s=sig&sp=sg&url={encoded}"),
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "bitrate": 128_000,
                        "audioQuality": "AUDIO_QUALITY_MEDIUM"
                    }
                ]
            }
        })
    }

    async fn mock_watch(server: &MockServer) -> httpmock::Mock<'_> {
        let html = format!(r#"<html><script>ytcfg.set({{"VISITOR_DATA":"{VISITOR}"}});</script></html>"#);

        server
            .mock_async(|when, then| {
                when.method(GET).path("/watch");
                then.status(200).body(html);
            })
            .await
    }

    async fn mock_visionos(server: &MockServer, json: serde_json::Value) {
        server
            .mock_async(|when, then| {
                when.method(POST)
                    .path("/youtubei/v1/player")
                    .header("X-Goog-Visitor-Id", VISITOR)
                    .body_includes(r#""clientName":"VISIONOS""#);
                then.status(200).json_body(json);
            })
            .await;
    }

    async fn mock_media<'s>(server: &'s MockServer, path: &str, status: u16) -> httpmock::Mock<'s> {
        server
            .mock_async(|when, then| {
                when.method(GET).path(path).header("Range", "bytes=0-");
                then.status(status).body("x");
            })
            .await
    }

    /// The `/tv` page and the player script; returns their mocks.
    async fn mock_tv_player(server: &MockServer) -> (httpmock::Mock<'_>, httpmock::Mock<'_>) {
        let page = server
            .mock_async(|when, then| {
                when.method(GET).path("/tv");
                then.status(200)
                    .body(format!(r#"{{"jsUrl":"/s/player/{PLAYER_ID}/tv-player-ias.vflset/tv-player-ias.js"}}"#));
            })
            .await;
        let script = server
            .mock_async(|when, then| {
                when.method(GET).path(PLAYER_JS_PATH);
                then.status(200).body(PLAYER_JS);
            })
            .await;

        (page, script)
    }

    /// The player answer of a TV `client`.
    async fn mock_tv_client(server: &MockServer, client: &Client, json: serde_json::Value) {
        let client_name = format!(r#""clientName":"{}""#, client.name);

        server
            .mock_async(|when, then| {
                when.method(POST)
                    .path("/youtubei/v1/player")
                    .header("X-YouTube-Client-Name", client.id)
                    .body_includes(client_name)
                    .body_includes(r#""signatureTimestamp":20802"#);
                then.status(200).json_body(json);
            })
            .await;
    }

    /// The solved media urls of [`tv_json`] under `/<prefix>`, answering `status`.
    async fn mock_tv_media<'s>(server: &'s MockServer, prefix: &str, status: u16) -> [httpmock::Mock<'s>; 2] {
        let video = server
            .mock_async(|when, then| {
                when.method(GET).path(format!("/{prefix}/video")).query_param("n", "cba");
                then.status(status).body("x");
            })
            .await;
        let audio = server
            .mock_async(|when, then| {
                when.method(GET).path(format!("/{prefix}/audio")).query_param("n", "zyx").query_param("sg", "SIG");
                then.status(status).body("x");
            })
            .await;

        [video, audio]
    }

    /// VISIONOS answers with urls googlevideo refuses.
    async fn mock_refused_visionos(server: &MockServer) {
        mock_visionos(server, adaptive_json(server)).await;
        mock_media(server, "/video", 403).await;
        mock_media(server, "/audio", 403).await;
    }

    async fn resolve(server: &MockServer, cache: Option<Arc<dyn PlayerCache>>) -> Playback {
        Resolver::new(server.base_url(), cache).resolve(&id(), &net()).await.unwrap()
    }

    #[tokio::test]
    async fn plain_url_with_visitor() {
        let server = MockServer::start_async().await;
        let media = server.url("/v?rate=1");
        mock_watch(&server).await;
        mock_visionos(&server, muxed_json(&media)).await;
        mock_media(&server, "/v", 206).await;

        let play = resolve(&server, None).await;

        let expected = Playback {
            video_url: media,
            audio_url: None,
            http_header_fields: vec![format!("User-Agent: {}", VISIONOS.user_agent)],
            title: Some("Trailer".to_owned()),
            duration: Some(120.0),
        };
        assert_eq!(play, expected);
    }

    #[tokio::test]
    async fn adaptive_pair() {
        let server = MockServer::start_async().await;
        mock_watch(&server).await;
        mock_visionos(&server, adaptive_json(&server)).await;
        mock_media(&server, "/video", 206).await;
        mock_media(&server, "/audio", 206).await;

        let play = resolve(&server, None).await;

        assert_eq!(play.video_url, server.url("/video"));
        assert_eq!(play.audio_url, Some(server.url("/audio")));
    }

    #[tokio::test]
    async fn unplayable_on_visionos_plays_on_tv() {
        let server = MockServer::start_async().await;
        mock_watch(&server).await;
        mock_visionos(&server, unplayable_json()).await;
        mock_tv_player(&server).await;
        mock_tv_client(&server, &TV_SIMPLY, tv_json(&server, "simply")).await;
        mock_tv_media(&server, "simply", 206).await;

        let play = resolve(&server, None).await;

        assert_eq!(play.video_url, server.url("/simply/video?n=cba"));
    }

    #[tokio::test]
    async fn unplayable_everywhere() {
        let server = MockServer::start_async().await;
        mock_watch(&server).await;
        mock_visionos(&server, unplayable_json()).await;
        mock_tv_player(&server).await;
        mock_tv_client(&server, &TV_SIMPLY, unplayable_json()).await;
        mock_tv_client(&server, &TV_SAMSUNG, unplayable_json()).await;

        let result = Resolver::new(server.base_url(), None).resolve(&id(), &net()).await;

        assert!(matches!(result, Err(Error::Unplayable)), "{result:?}");
    }

    #[tokio::test]
    async fn network_failure_does_not_try_tv() {
        let server = MockServer::start_async().await;
        mock_watch(&server).await;
        let (page, _) = mock_tv_player(&server).await;
        server
            .mock_async(|when, then| {
                when.method(POST).path("/youtubei/v1/player");
                then.status(503);
            })
            .await;

        let result = Resolver::new(server.base_url(), None).resolve(&id(), &net()).await;

        assert!(matches!(result, Err(Error::Http(503))), "{result:?}");
        assert_eq!(page.calls_async().await, 0);
    }

    #[tokio::test]
    async fn rejected_visionos_falls_back_to_tv_simply() {
        let server = MockServer::start_async().await;
        let watch = mock_watch(&server).await;
        mock_visionos(&server, adaptive_json(&server)).await;
        mock_media(&server, "/video", 206).await;
        mock_media(&server, "/audio", 403).await;
        mock_tv_player(&server).await;
        mock_tv_client(&server, &TV_SIMPLY, tv_json(&server, "simply")).await;
        mock_tv_media(&server, "simply", 206).await;

        let play = resolve(&server, None).await;

        assert_eq!(play.video_url, server.url("/simply/video?n=cba"));
        assert_eq!(play.audio_url, Some(server.url("/simply/audio?n=zyx&sg=SIG")));
        assert_eq!(play.http_header_fields, vec![format!("User-Agent: {}", TV_SIMPLY.user_agent)]);
        assert_eq!(watch.calls_async().await, 1);
    }

    #[tokio::test]
    async fn rejected_simply_waits_out_the_samsung_pause() {
        let server = MockServer::start_async().await;
        mock_watch(&server).await;
        mock_refused_visionos(&server).await;
        mock_tv_player(&server).await;
        mock_tv_client(&server, &TV_SIMPLY, tv_json(&server, "simply")).await;
        mock_tv_media(&server, "simply", 403).await;
        mock_tv_client(&server, &TV_SAMSUNG, tv_json(&server, "samsung")).await;
        let paused = mock_tv_media(&server, "samsung", 403).await;
        let end_pause = async {
            while paused[0].calls_async().await == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }

            for mock in paused {
                mock.delete_async().await;
            }

            mock_tv_media(&server, "samsung", 206).await
        };

        let (play, resumed) = tokio::join!(resolve(&server, None), end_pause);

        assert_eq!(play.video_url, server.url("/samsung/video?n=cba"));
        assert_eq!(play.http_header_fields, vec![format!("User-Agent: {}", TV_SAMSUNG.user_agent)]);
        assert_eq!(resumed[0].calls_async().await, 1);
    }

    /// googlevideo serving the start of a url but not its end, as it did for `TVHTML5_SIMPLY` past the first minute.
    #[tokio::test]
    async fn refused_tail_falls_back_to_the_next_client() {
        let server = MockServer::start_async().await;
        mock_watch(&server).await;
        mock_refused_visionos(&server).await;
        mock_tv_player(&server).await;
        mock_tv_client(&server, &TV_SIMPLY, tv_json(&server, "simply")).await;
        let tail = server
            .mock_async(|when, then| {
                when.method(GET).path("/simply/video").header("Range", "bytes=9-9");
                then.status(403);
            })
            .await;
        server
            .mock_async(|when, then| {
                when.method(GET).path("/simply/video").header("Range", "bytes=0-");
                then.status(206).header("Content-Range", "bytes 0-9/10").body("0123456789");
            })
            .await;
        mock_tv_media(&server, "simply", 206).await;
        mock_tv_client(&server, &TV_SAMSUNG, tv_json(&server, "samsung")).await;
        mock_tv_media(&server, "samsung", 206).await;

        let play = resolve(&server, None).await;

        assert_eq!(play.video_url, server.url("/samsung/video?n=cba"));
        assert!(tail.calls_async().await >= 1);
    }

    #[tokio::test]
    async fn tv_player_stays_loaded() {
        let server = MockServer::start_async().await;
        mock_watch(&server).await;
        mock_refused_visionos(&server).await;
        let (page, script) = mock_tv_player(&server).await;
        mock_tv_client(&server, &TV_SIMPLY, tv_json(&server, "simply")).await;
        mock_tv_media(&server, "simply", 206).await;
        let resolver = Resolver::new(server.base_url(), None);

        for _ in 0..2 {
            resolver.resolve(&id(), &net()).await.unwrap();
        }

        assert_eq!((page.calls_async().await, script.calls_async().await), (1, 1));
    }

    #[tokio::test]
    async fn cached_player_is_not_downloaded() {
        let server = MockServer::start_async().await;
        mock_watch(&server).await;
        mock_refused_visionos(&server).await;
        let (_, script) = mock_tv_player(&server).await;
        mock_tv_client(&server, &TV_SIMPLY, tv_json(&server, "simply")).await;
        mock_tv_media(&server, "simply", 206).await;
        let cache: Arc<dyn PlayerCache> = Arc::new(MemoryCache::default());

        resolve(&server, Some(Arc::clone(&cache))).await;
        resolve(&server, Some(cache)).await;

        assert_eq!(script.calls_async().await, 1);
    }

    #[tokio::test]
    #[ignore = "hits live youtube"]
    async fn resolve_reaches_youtube() {
        let net = NetConfig { use_system_proxy: true, dns_bypass: true, custom_doh_url: String::new() };
        let id = VideoId::parse("jNQXAC9IVRw").unwrap();

        let result = Resolver::new("https://www.youtube.com", None).resolve(&id, &net).await;

        let is_offline = matches!(result, Err(Error::Http(_) | Error::Request(_)));
        let is_refused = matches!(result, Err(Error::Unplayable | Error::Rejected(_)));
        assert!(result.is_ok() || is_offline || is_refused, "{result:?}");
    }
}
