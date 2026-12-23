//! Which addresses a plugin may reach.

use cinebox_net::{Reach, is_internet_host};
use url::Url;

use super::FetchError;
use crate::manifest::HostPattern;

/// Where a plugin may go: the sites the user agreed to and the addresses the user typed into its settings.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Access {
    pub(crate) hosts: Vec<HostPattern>,

    /// Host and port of every `url` setting. These may be on the local network.
    pub(crate) own_servers: Vec<(String, u16)>,
}

impl Access {
    /// `None` for a url without a host, or without a port when its scheme has no usual one.
    pub(crate) fn server_of(url: &Url) -> Option<(String, u16)> {
        Some((url.host_str()?.to_owned(), url.port_or_known_default()?))
    }

    pub(super) fn reach(&self, url: &Url) -> Result<Reach, FetchError> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(FetchError::Scheme(url.scheme().to_owned()));
        }

        let Some(server) = Self::server_of(url) else { return Err(FetchError::NotAllowed(String::new())) };

        if self.own_servers.contains(&server) {
            return Ok(Reach::Anywhere);
        }

        let (host, _) = server;

        if self.hosts.iter().any(|pattern| pattern.matches(&host)) {
            return Ok(Reach::Internet);
        }

        Err(FetchError::NotAllowed(host))
    }

    /// Whether the player may open `url`. Any public site will do: nobody can foresee where a video is served from.
    #[must_use]
    pub(crate) fn can_play(&self, url: &Url) -> bool {
        let is_own_server = matches!(self.reach(url), Ok(Reach::Anywhere));

        is_own_server || url.host_str().is_some_and(is_internet_host)
    }
}
