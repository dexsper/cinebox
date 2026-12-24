//! `fetch` without the JavaScript part: which addresses a plugin may reach, redirects, cookies and limits.

mod access;
mod answer;
mod error;
mod hop;
mod picture;

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use cinebox_net::{NetConfig, Reach, send_guarded};
use cookie_store::{CookieStore, RawCookie};
use reqwest::header::{COOKIE, HeaderMap, HeaderValue, SET_COOKIE};
use reqwest::{Request, Response};
use tokio::sync::Semaphore;
use url::Url;

use crate::MEBIBYTE;
use hop::{Hop, redirect_target};

pub(crate) use access::{Access, is_tmdb_picture};
pub(crate) use answer::FetchAnswer;
pub use error::FetchError;
pub(crate) use hop::{FetchRequest, RedirectMode};
pub(crate) use picture::fetch_picture;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REDIRECTS: usize = 10;
const MAX_BODY_BYTES: usize = 16 * MEBIBYTE;
const MAX_PARALLEL: usize = 6;

/// The network settings of the app, as they are now.
pub(crate) type SharedNet = Arc<RwLock<NetConfig>>;

/// The network as one plugin sees it. Cookies live as long as the plugin runs.
pub(crate) struct Web {
    // A poisoned lock is used as it is: the settings and the access are replaced whole, and of the cookies a panic
    // can lose no more than the ones it was storing.
    net: SharedNet,
    access: RwLock<Access>,
    cookies: Mutex<CookieStore>,
    permits: Semaphore,
}

/// A way to the network with rules of its own about the addresses.
trait Route {
    /// Sends one request, if its address is allowed.
    fn send(&self, hop: &Hop) -> impl Future<Output = Result<Response, FetchError>> + Send;
}

impl Web {
    pub(crate) fn new(net: SharedNet, access: Access) -> Self {
        Self {
            net,
            access: RwLock::new(access),
            cookies: Mutex::new(CookieStore::new()),
            permits: Semaphore::new(MAX_PARALLEL),
        }
    }

    pub(crate) fn set_access(&self, access: Access) {
        *self.access.write().unwrap_or_else(PoisonError::into_inner) = access;
    }

    /// # Errors
    ///
    /// Everything but an answer: a status like 404 is an answer.
    pub(crate) async fn fetch(&self, request: FetchRequest) -> Result<FetchAnswer, FetchError> {
        // The queue is not a part of the timeout, or many slow requests would fail one another.
        // Waiting fails only for a closed queue, and nothing closes this one.
        let _permit = self.permits.acquire().await;

        answer(self, Hop::first(request)?, MAX_BODY_BYTES).await
    }

    fn request(&self, hop: &Hop) -> Request {
        let mut request = hop.request();
        let is_jar_used = hop.has_cookies && !hop.headers.contains_key(COOKIE);

        if is_jar_used && let Some(cookies) = self.cookies_for(&hop.url) {
            request.headers_mut().insert(COOKIE, cookies);
        }

        request
    }

    fn cookies_for(&self, url: &Url) -> Option<HeaderValue> {
        let cookies = self.cookies.lock().unwrap_or_else(PoisonError::into_inner);
        let pairs = cookies.get_request_values(url).map(|(name, value)| format!("{name}={value}"));
        let pairs: Vec<String> = pairs.collect();

        if pairs.is_empty() {
            return None;
        }

        HeaderValue::from_str(&pairs.join("; ")).ok()
    }

    fn remember_cookies(&self, url: &Url, headers: &HeaderMap) {
        let texts = headers.get_all(SET_COOKIE).iter().filter_map(|value| value.to_str().ok());
        let parsed = texts.filter_map(|text| RawCookie::parse(text.to_owned()).ok());

        self.cookies.lock().unwrap_or_else(PoisonError::into_inner).store_response_cookies(parsed, url);
    }
}

impl Route for Web {
    async fn send(&self, hop: &Hop) -> Result<Response, FetchError> {
        let reach = self.access.read().unwrap_or_else(PoisonError::into_inner).reach(&hop.url)?;
        let response = send(&self.net, self.request(hop), reach).await?;

        if hop.has_cookies {
            self.remember_cookies(&hop.url, response.headers());
        }

        Ok(response)
    }
}

impl fmt::Debug for Web {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Web").field("access", &self.access).finish_non_exhaustive()
    }
}

async fn send(net: &SharedNet, request: Request, reach: Reach) -> Result<Response, FetchError> {
    // Replaced whole, so a poisoned lock still holds valid settings.
    let net = net.read().unwrap_or_else(PoisonError::into_inner).clone();

    send_guarded(&net, CONNECT_TIMEOUT, request, reach).await.map_err(FetchError::Network)
}

async fn follow(route: &impl Route, mut hop: Hop) -> Result<(Hop, Response), FetchError> {
    for _ in 0..=MAX_REDIRECTS {
        let response = route.send(&hop).await?;
        let target = redirect_target(&hop.url, &response);

        let next = match hop.redirect {
            RedirectMode::Follow => target,
            RedirectMode::Refuse if target.is_some() => return Err(FetchError::Redirected),
            RedirectMode::Manual | RedirectMode::Refuse => None,
        };

        let Some(next) = next else { return Ok((hop, response)) };

        hop = hop.redirected(response.status(), next);
    }

    Err(FetchError::TooManyRedirects)
}

/// What the redirects of `hop` end with, all within one timeout.
async fn answer(route: &impl Route, hop: Hop, max_body_bytes: usize) -> Result<FetchAnswer, FetchError> {
    let answer = async {
        let (hop, response) = follow(route, hop).await?;

        FetchAnswer::read(hop, response, max_body_bytes).await
    };

    tokio::time::timeout(REQUEST_TIMEOUT, answer).await.unwrap_or(Err(FetchError::TimedOut))
}

#[cfg(test)]
mod tests {
    use cinebox_net::GuardedError;
    use futures_util::future::join_all;
    use httpmock::MockServer;
    use httpmock::prelude::{GET, POST};
    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::manifest::HostPattern;

    fn web(hosts: &[&str], own_servers: &[&MockServer]) -> Web {
        let own_servers = own_servers.iter().map(|server| (server.host(), server.port())).collect();
        let hosts = hosts.iter().map(|host| HostPattern::parse(host).unwrap()).collect();

        Web::new(SharedNet::default(), Access { hosts, own_servers })
    }

    fn get(url: impl Into<String>) -> FetchRequest {
        FetchRequest {
            method: "GET".to_owned(),
            url: url.into(),
            headers: Vec::new(),
            body: None,
            redirect: RedirectMode::Follow,
            has_cookies: true,
        }
    }

    fn header(name: &str, value: &str) -> (String, String) {
        (name.to_owned(), value.to_owned())
    }

    #[tokio::test]
    async fn only_declared_hosts_are_reached() {
        let web = web(&["example.com"], &[]);
        let error = async |url: &str| web.fetch(get(url)).await.unwrap_err().to_string();

        assert_eq!(error("https://other.com/?token=1").await, "other.com is not in the plugin's `hosts`");
        assert_eq!(error("https://example.com.evil.com/").await, "example.com.evil.com is not in the plugin's `hosts`");
        assert_eq!(error("file:///etc/passwd").await, "only http and https urls can be fetched, not file");
    }

    #[tokio::test]
    async fn any_site_does_not_mean_the_local_network() {
        let server = MockServer::start_async().await;
        let web = web(&["*"], &[]);

        for host in ["127.0.0.1", "localhost", "[::1]", "0x7f000001", "nas"] {
            let error = web.fetch(get(format!("http://{host}:{}/", server.port()))).await.unwrap_err();

            assert!(matches!(error, FetchError::Network(GuardedError::Local(_))), "{host} {error}");
        }
    }

    #[tokio::test]
    async fn a_server_from_the_settings_is_reached_only_at_its_port() {
        let (own, other) = (MockServer::start_async().await, MockServer::start_async().await);
        own.mock_async(|when, then| {
            when.path("/ok");
            then.status(200).body("ok");
        })
        .await;
        own.mock_async(|when, then| {
            when.path("/away");
            then.status(302).header("location", other.url("/"));
        })
        .await;

        let web = web(&[], &[&own]);

        assert_eq!(web.fetch(get(own.url("/ok"))).await.unwrap().body, b"ok");
        assert!(matches!(web.fetch(get(other.url("/"))).await, Err(FetchError::NotAllowed(_))));
        assert!(matches!(web.fetch(get(own.url("/away"))).await, Err(FetchError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn credentials_do_not_follow_a_redirect_to_another_server() {
        let (first, second) = (MockServer::start_async().await, MockServer::start_async().await);
        first
            .mock_async(|when, then| {
                when.path("/start").header("authorization", "Bearer 1").header("cookie", "a=1");
                then.status(302).header("location", first.url("/same"));
            })
            .await;
        first
            .mock_async(|when, then| {
                when.path("/same").header("authorization", "Bearer 1").header("cookie", "a=1");
                then.status(307).header("location", second.url("/end"));
            })
            .await;
        let end = second
            .mock_async(|when, then| {
                when.path("/end").header("x-kept", "1").header_missing("authorization").header_missing("cookie");
                then.status(200);
            })
            .await;

        let mut request = get(first.url("/start"));
        request.headers = vec![header("Authorization", "Bearer 1"), header("Cookie", "a=1"), header("X-Kept", "1")];
        let answer = web(&[], &[&first, &second]).fetch(request).await.unwrap();

        end.assert_async().await;
        assert!(answer.is_redirected && answer.url == second.url("/end"));
    }

    #[tokio::test]
    async fn a_post_turns_into_a_get_after_a_plain_redirect() {
        let server = MockServer::start_async().await;
        server
            .mock_async(|when, then| {
                when.method(POST).path("/login").body("a=1");
                then.status(302).header("location", "/home");
            })
            .await;
        server
            .mock_async(|when, then| {
                when.method(GET).path("/home").header_missing("content-type");
                then.status(200).body("home");
            })
            .await;

        let mut request = get(server.url("/login"));
        request.method = "POST".to_owned();
        request.body = Some(b"a=1".to_vec());
        request.headers = vec![header("Content-Type", "text/plain")];

        assert_eq!(web(&[], &[&server]).fetch(request).await.unwrap().body, b"home");
    }

    #[tokio::test]
    async fn cookies_are_kept_and_every_one_is_shown() {
        let server = MockServer::start_async().await;
        server
            .mock_async(|when, then| {
                when.path("/set");
                then.status(302)
                    .header("location", "/away")
                    .header("set-cookie", "a=1; Path=/")
                    .header("set-cookie", "b=2");
            })
            .await;
        let check = server
            .mock_async(|when, then| {
                when.path("/check").cookie("a", "1").cookie("b", "2");
                then.status(200);
            })
            .await;

        let web = web(&[], &[&server]);
        let mut request = get(server.url("/set"));
        request.redirect = RedirectMode::Manual;

        let answer = web.fetch(request).await.unwrap();
        let cookies = answer.headers.iter().filter(|(name, _)| name == "set-cookie").count();
        web.fetch(get(server.url("/check"))).await.unwrap();

        assert_eq!((answer.status, cookies), (302, 2));
        check.assert_async().await;
    }

    #[tokio::test]
    async fn a_redirect_can_be_refused() {
        let server = MockServer::start_async().await;
        server
            .mock_async(|when, then| {
                when.path("/start");
                then.status(302).header("location", "/away");
            })
            .await;

        let mut request = get(server.url("/start"));
        request.redirect = RedirectMode::Refuse;

        assert!(matches!(web(&[], &[&server]).fetch(request).await, Err(FetchError::Redirected)));
    }

    #[tokio::test]
    async fn headers_of_the_connection_and_line_breaks_are_refused() {
        let web = web(&["example.com"], &[]);
        let send = async |name: &str, value: &str| {
            let mut request = get("https://example.com/");
            request.headers = vec![header(name, value)];

            web.fetch(request).await.unwrap_err()
        };

        assert!(matches!(send("Host", "evil.com").await, FetchError::ForbiddenHeader(_)));
        assert!(matches!(send("Proxy-Authorization", "1").await, FetchError::ForbiddenHeader(_)));
        assert!(matches!(send("X-A", "1\r\nHost: evil.com").await, FetchError::Malformed(_)));
    }

    #[tokio::test]
    async fn one_request_too_many_waits_for_the_others() {
        let server = MockServer::start_async().await;
        let slow = server.mock_async(|when, then| {
            when.path("/slow");
            then.status(200).delay(Duration::from_millis(1_500));
        });

        let slow = slow.await;
        let web = web(&[], &[&server]);
        let requests = (0..=MAX_PARALLEL).map(|_| web.fetch(get(server.url("/slow"))));

        let arrived_at_once = async {
            while slow.calls_async().await < MAX_PARALLEL {
                sleep(Duration::from_millis(5)).await;
            }

            // Enough for one more, if it did not wait.
            sleep(Duration::from_millis(300)).await;

            slow.calls_async().await
        };

        let arrived_at_once = timeout(Duration::from_secs(10), arrived_at_once);
        let (answers, arrived_at_once) = futures_util::join!(join_all(requests), arrived_at_once);

        assert!(answers.iter().all(Result::is_ok));
        assert_eq!(arrived_at_once, Ok(MAX_PARALLEL));
        assert_eq!(slow.calls_async().await, MAX_PARALLEL + 1);
    }

    #[tokio::test]
    async fn redirects_end() {
        let server = MockServer::start_async().await;
        server
            .mock_async(|when, then| {
                when.path("/loop");
                then.status(302).header("location", "/loop");
            })
            .await;

        let looped = web(&[], &[&server]).fetch(get(server.url("/loop"))).await;

        assert!(matches!(looped, Err(FetchError::TooManyRedirects)));
    }

    #[tokio::test]
    async fn big_bodies_are_refused() {
        let server = MockServer::start_async().await;
        server
            .mock_async(|when, then| {
                when.path("/big");
                then.status(200).body(vec![b' '; MAX_BODY_BYTES + 1]);
            })
            .await;

        let answer = web(&[], &[&server]).fetch(get(server.url("/big"))).await;

        assert!(matches!(answer, Err(FetchError::TooBig(MAX_BODY_BYTES))));
    }
}
