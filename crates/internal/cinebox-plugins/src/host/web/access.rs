//! Which addresses a plugin may reach.

use cinebox_net::{Reach, is_internet_host};
use url::Url;

use super::FetchError;
use crate::manifest::HostPattern;

const TMDB_PICTURES_HOST: &str = "image.tmdb.org";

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

    /// Where the app may load a picture for the plugin from. Those of TMDB are open to every plugin.
    pub(crate) fn reach_picture(&self, url: &Url) -> Result<Reach, FetchError> {
        match self.reach(url) {
            Err(FetchError::NotAllowed(_)) if is_tmdb_picture(url) => Ok(Reach::Internet),
            reach => reach,
        }
    }

    /// Whether the player may open `url`. Any public site will do: nobody can foresee where a video is served from.
    #[must_use]
    pub(crate) fn can_play(&self, url: &Url) -> bool {
        let is_own_server = matches!(self.reach(url), Ok(Reach::Anywhere));

        is_own_server || url.host_str().is_some_and(is_internet_host)
    }
}

pub(crate) fn is_tmdb_picture(url: &Url) -> bool {
    url.host_str() == Some(TMDB_PICTURES_HOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn can_show(url: &str) -> bool {
        let hosts = vec![HostPattern::parse("*.example.com").unwrap()];
        let access = Access { hosts, own_servers: vec![("192.168.1.5".to_owned(), 8096)] };

        access.reach_picture(&Url::parse(url).unwrap()).is_ok()
    }

    #[test]
    fn pictures_come_from_agreed_hosts_own_servers_and_tmdb() {
        for url in ["https://cdn.example.com/1.jpg", "http://192.168.1.5:8096/1.jpg", "https://image.tmdb.org/1.jpg"] {
            assert!(can_show(url), "{url}");
        }
    }

    #[test]
    fn pictures_from_other_places_are_refused() {
        for url in ["https://a.com/1.jpg", "http://192.168.1.5/1.jpg", "https://image.tmdb.org.a.com/1.jpg"] {
            assert!(!can_show(url), "{url}");
        }
    }
}
