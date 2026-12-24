//! A request of a plugin, and what is left of it after each redirect.

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION};
use reqwest::{Method, Request, Response, StatusCode};
use url::{Origin, Url};

use super::FetchError;

const CONNECTION_HEADERS: [&str; 10] = [
    "accept-encoding",
    "connection",
    "content-length",
    "expect",
    "host",
    "keep-alive",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RedirectMode {
    Follow,

    /// Give the redirect itself to the plugin.
    Manual,

    Refuse,
}

pub(crate) struct FetchRequest {
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Option<Vec<u8>>,
    pub(crate) redirect: RedirectMode,
    pub(crate) has_cookies: bool,
}

/// A request to one address, on the way through the redirects.
pub(super) struct Hop {
    pub(super) url: Url,
    pub(super) method: Method,
    pub(super) headers: HeaderMap,
    pub(super) body: Option<Vec<u8>>,
    pub(super) redirect: RedirectMode,
    pub(super) has_cookies: bool,
    pub(super) is_redirected: bool,
}

impl Hop {
    pub(super) fn first(request: FetchRequest) -> Result<Self, FetchError> {
        let FetchRequest { method, url, headers, body, redirect, has_cookies } = request;

        let Ok(url) = Url::parse(&url) else { return Err(FetchError::Malformed("url".to_owned())) };

        let Ok(method) = Method::from_bytes(method.as_bytes()) else { return Err(FetchError::Malformed(method)) };

        let headers = parse_headers(headers)?;
        Ok(Self { url, method, headers, body, redirect, has_cookies, is_redirected: false })
    }

    /// A plain request of the app itself: nothing of a plugin goes with it.
    pub(super) fn for_picture(url: Url) -> Self {
        Self {
            url,
            method: Method::GET,
            headers: HeaderMap::new(),
            body: None,
            redirect: RedirectMode::Follow,
            has_cookies: false,
            is_redirected: false,
        }
    }

    pub(super) fn request(&self) -> Request {
        let mut request = Request::new(self.method.clone(), self.url.clone());
        *request.headers_mut() = self.headers.clone();
        *request.body_mut() = self.body.clone().map(Into::into);

        request
    }

    /// The request browsers send to `next`: without its body where they drop it, without secrets on another server.
    pub(super) fn redirected(mut self, status: StatusCode, next: Url) -> Self {
        let is_moved = matches!(status, StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND);
        let is_moved_post = is_moved && self.method == Method::POST;
        let is_see_other = status == StatusCode::SEE_OTHER && self.method != Method::HEAD;

        if is_moved_post || is_see_other {
            self.method = Method::GET;
            self.body = None;
            self.headers.remove(CONTENT_TYPE);
        }

        if !is_same_origin(&self.url.origin(), &next.origin()) {
            self.headers.remove(AUTHORIZATION);
            self.headers.remove(COOKIE);
        }

        Self { url: next, is_redirected: true, ..self }
    }
}

fn is_forbidden(header: &str) -> bool {
    let name = header.to_ascii_lowercase();
    name.starts_with("proxy-") || CONNECTION_HEADERS.contains(&name.as_str())
}

fn parse_headers(headers: Vec<(String, String)>) -> Result<HeaderMap, FetchError> {
    let mut parsed = HeaderMap::new();

    for (name, value) in headers {
        if is_forbidden(&name) {
            return Err(FetchError::ForbiddenHeader(name));
        }

        // Both conversions refuse line breaks, so a value cannot add headers of its own.
        let header = HeaderName::try_from(&name).ok().zip(HeaderValue::from_bytes(value.as_bytes()).ok());

        let Some((header_name, header_value)) = header else { return Err(FetchError::Malformed(name)) };

        parsed.append(header_name, header_value);
    }

    Ok(parsed)
}

fn is_same_origin(from: &Origin, to: &Origin) -> bool {
    from.is_tuple() && from == to
}

/// `None` when `response`, the answer from `from`, is no redirect or names no valid address.
pub(super) fn redirect_target(from: &Url, response: &Response) -> Option<Url> {
    if !matches!(response.status().as_u16(), 301 | 302 | 303 | 307 | 308) {
        return None;
    }

    let location = response.headers().get(LOCATION)?;
    from.join(&String::from_utf8_lossy(location.as_bytes())).ok()
}
