//! Urls and queries, parsed and changed as browsers do it.

use url::{Url, form_urlencoded, quirks};

/// A part of a url that can be changed on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UrlPart {
    Protocol,
    Username,
    Password,
    Host,
    Hostname,
    Port,
    Pathname,
    Search,
    Hash,
}

impl UrlPart {
    /// By the name JavaScript has for it.
    pub(super) fn parse(name: &str) -> Option<Self> {
        match name {
            "protocol" => Some(Self::Protocol),
            "username" => Some(Self::Username),
            "password" => Some(Self::Password),
            "host" => Some(Self::Host),
            "hostname" => Some(Self::Hostname),
            "port" => Some(Self::Port),
            "pathname" => Some(Self::Pathname),
            "search" => Some(Self::Search),
            "hash" => Some(Self::Hash),
            _ => None,
        }
    }
}

pub(super) fn parse_url(url: &str, base: Option<&str>) -> Option<Url> {
    let Some(base) = base else { return Url::parse(url).ok() };

    Url::parse(base).ok()?.join(url).ok()
}

/// The parts of a url under the names JavaScript has for them.
pub(super) fn url_parts(url: &Url) -> [(&'static str, String); 11] {
    [
        ("href", quirks::href(url).to_owned()),
        ("origin", quirks::origin(url)),
        ("protocol", quirks::protocol(url).to_owned()),
        ("username", quirks::username(url).to_owned()),
        ("password", quirks::password(url).to_owned()),
        ("host", quirks::host(url).to_owned()),
        ("hostname", quirks::hostname(url).to_owned()),
        ("port", quirks::port(url).to_owned()),
        ("pathname", quirks::pathname(url).to_owned()),
        ("search", quirks::search(url).to_owned()),
        ("hash", quirks::hash(url).to_owned()),
    ]
}

/// `None` when `value` cannot be that part of this url.
pub(super) fn change_url(mut url: Url, part: UrlPart, value: &str) -> Option<Url> {
    match part {
        UrlPart::Protocol => quirks::set_protocol(&mut url, value).ok()?,
        UrlPart::Username => quirks::set_username(&mut url, value).ok()?,
        UrlPart::Password => quirks::set_password(&mut url, value).ok()?,
        UrlPart::Host => quirks::set_host(&mut url, value).ok()?,
        UrlPart::Hostname => quirks::set_hostname(&mut url, value).ok()?,
        UrlPart::Port => quirks::set_port(&mut url, value).ok()?,
        UrlPart::Pathname => quirks::set_pathname(&mut url, value),
        UrlPart::Search => quirks::set_search(&mut url, value),
        UrlPart::Hash => quirks::set_hash(&mut url, value),
    }

    Some(url)
}

pub(super) fn parse_query(query: &str) -> Vec<(String, String)> {
    form_urlencoded::parse(query.as_bytes()).into_owned().collect()
}

pub(super) fn format_query(pairs: &[(String, String)]) -> String {
    form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()
}
