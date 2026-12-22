//! The sites a plugin declares and the user agrees to.

use std::fmt;
use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use url::Host;

/// One entry of `hosts`, checked: `*`, `example.com` or `*.example.com`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct HostPattern(Scope);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Scope {
    /// Any public site.
    Any,

    /// Exactly this host.
    Exact(String),

    /// Every host below one, not the host itself. Holds the part after the star, with the dot.
    Below(String),
}

/// Why an entry of `hosts` is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum HostPatternError {
    #[error("{0:?} is not a host name; write it without a scheme, port or path")]
    NotAHost(String),

    #[error("{0:?} covers a whole top-level domain; write \"*\" for any site")]
    TooWide(String),

    #[error("{0:?} is on the local network; ask for it with a setting of type \"url\"")]
    Local(String),
}

impl HostPattern {
    /// # Errors
    ///
    /// Anything that is not `*`, a host name, or `*.` and a host name of at least two parts.
    pub fn parse(pattern: &str) -> Result<Self, HostPatternError> {
        if pattern == "*" {
            return Ok(Self(Scope::Any));
        }

        let Some(parent) = pattern.strip_prefix("*.") else { return host_of(pattern).map(Scope::Exact).map(Self) };

        if !parent.is_empty() && !parent.contains('.') {
            return Err(HostPatternError::TooWide(pattern.to_owned()));
        }

        let host = host_of(pattern)?;

        if host.parse::<IpAddr>().is_ok() {
            return Err(HostPatternError::NotAHost(pattern.to_owned()));
        }

        Ok(Self(Scope::Below(format!(".{host}"))))
    }

    /// Whether this is `*`, which the user is warned about.
    #[must_use]
    pub fn is_any(&self) -> bool {
        self.0 == Scope::Any
    }

    /// `host` is what `Url::host_str` gives: lower case, international names in their `xn--` form.
    #[must_use]
    pub fn matches(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.');

        match &self.0 {
            Scope::Any => true,
            Scope::Exact(exact) => host == exact,
            Scope::Below(suffix) => host.len() > suffix.len() && host.ends_with(suffix.as_str()),
        }
    }

    /// Whether every host `other` matches is matched by this pattern too.
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        match &other.0 {
            Scope::Any => self.is_any(),
            Scope::Exact(host) => self.matches(host),
            Scope::Below(narrower) => match &self.0 {
                Scope::Any => true,
                Scope::Exact(_) => false,
                Scope::Below(suffix) => narrower.ends_with(suffix.as_str()),
            },
        }
    }
}

impl fmt::Display for HostPattern {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Scope::Any => formatter.write_str("*"),
            Scope::Exact(host) => formatter.write_str(host),
            Scope::Below(suffix) => write!(formatter, "*{suffix}"),
        }
    }
}

impl TryFrom<String> for HostPattern {
    type Error = HostPatternError;

    fn try_from(pattern: String) -> Result<Self, Self::Error> {
        Self::parse(&pattern)
    }
}

impl From<HostPattern> for String {
    fn from(pattern: HostPattern) -> Self {
        pattern.to_string()
    }
}

fn host_of(pattern: &str) -> Result<String, HostPatternError> {
    let written = pattern.strip_prefix("*.").unwrap_or(pattern);
    let parsed = Host::parse(written).map_err(|_| HostPatternError::NotAHost(pattern.to_owned()))?;
    let host = parsed.to_string();

    if !cinebox_net::is_internet_host(&host) {
        return Err(HostPatternError::Local(pattern.to_owned()));
    }

    // `Host::parse` lets through characters no real name has, the star among them.
    let is_name_char = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.[]:".contains(&byte);
    let is_name = host.bytes().all(is_name_char) && !host.ends_with('.') && !host.contains("..");

    if !is_name {
        return Err(HostPatternError::NotAHost(pattern.to_owned()));
    }

    Ok(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(pattern: &str) -> HostPattern {
        HostPattern::parse(pattern).unwrap()
    }

    #[test]
    fn a_star_matches_only_what_is_below() {
        let pattern = parse("*.CDN.example.com");

        assert!(pattern.matches("a.cdn.example.com"));
        assert!(pattern.matches("a.b.cdn.example.com."));
        assert!(!pattern.matches("cdn.example.com"));
        assert!(!pattern.matches("evilcdn.example.com"));
    }

    #[test]
    fn international_names_are_stored_as_urls_spell_them() {
        let url = url::Url::parse("https://Пример.рф/").unwrap();

        assert!(parse("пример.рф").matches(url.host_str().unwrap()));
    }

    #[test]
    fn what_is_not_a_public_host_is_refused() {
        for pattern in ["https://a.com", "a.com/x", "a.com:80", "", "*.", "a.*.com", "a b.com", "**.a.com"] {
            assert!(matches!(HostPattern::parse(pattern), Err(HostPatternError::NotAHost(_))), "{pattern}");
        }

        for pattern in ["localhost", "192.168.1.1", "nas.local", "0x7f.1", "*.nas.local"] {
            assert!(matches!(HostPattern::parse(pattern), Err(HostPatternError::Local(_))), "{pattern}");
        }
    }

    #[test]
    fn a_whole_top_level_domain_is_refused() {
        assert!(matches!(HostPattern::parse("*.com"), Err(HostPatternError::TooWide(_))));
    }

    #[test]
    fn only_a_lone_star_is_any_site() {
        assert!(parse("*").is_any());
        assert!(!parse("*.a.com").is_any());
        assert!(!parse("a.com").is_any());
    }

    #[test]
    fn json_holds_the_pattern_as_written_and_is_checked_when_read() {
        for pattern in ["*", "a.com", "*.a.com"] {
            let json = serde_json::to_string(&parse(pattern)).unwrap();

            assert_eq!(json, format!("{pattern:?}"));
            assert_eq!(serde_json::from_str::<HostPattern>(&json).unwrap(), parse(pattern));
        }

        assert!(serde_json::from_str::<HostPattern>("\"nas.local\"").is_err());
    }

    #[test]
    fn covering_tells_which_hosts_are_new() {
        assert!(parse("*").covers(&parse("*.a.com")));
        assert!(parse("*.a.com").covers(&parse("x.a.com")));
        assert!(parse("*.a.com").covers(&parse("*.x.a.com")));
        assert!(!parse("*.a.com").covers(&parse("a.com")));
        assert!(!parse("x.a.com").covers(&parse("*.a.com")));
        assert!(!parse("a.com").covers(&parse("*")));
    }
}
