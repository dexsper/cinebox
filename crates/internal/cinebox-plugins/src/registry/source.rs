//! Where plugins are installed from.

use std::fmt;

use serde::{Deserialize, Serialize};
use url::Url;

/// Where a plugin came from. Its id belongs to this place, and so do the data kept under the id.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum InstallSource {
    Link(Url),

    /// Name of the file the user picked.
    File(String),
}

impl InstallSource {
    /// `None` when `text` is no address. One without a scheme is taken as https.
    pub(super) fn parse_link(text: &str) -> Option<Url> {
        let text = text.trim();

        // `Url` would take the host of `example.com:8443/index.ts` for a scheme.
        let full = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
        let mut url = Url::parse(&full).ok()?;

        // It never reaches the server, so it does not make another place.
        url.set_fragment(None);

        Some(url)
    }

    /// Whether both lead to one place. The next version of a plugin usually has another file name, so every file counts
    /// as the same place. Who wrote it is another question: see [`super::Candidate::has_unknown_author`].
    pub(super) fn is_same_place(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Link(link), Self::Link(other_link)) => link == other_link,
            (Self::File(_), Self::File(_)) => true,
            (Self::Link(_), Self::File(_)) | (Self::File(_), Self::Link(_)) => false,
        }
    }
}

/// For the screen of the user, who typed the link in. `Debug` is for the logs.
impl fmt::Display for InstallSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(url) => url.fmt(formatter),
            Self::File(name) => formatter.write_str(name),
        }
    }
}

/// Shows only the host of a link: the rest may hold a token.
impl fmt::Debug for InstallSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link(url) => formatter.debug_tuple("Link").field(&url.host_str()).finish(),
            Self::File(name) => formatter.debug_tuple("File").field(name).finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(text: &str) -> InstallSource {
        InstallSource::Link(InstallSource::parse_link(text).unwrap())
    }

    #[test]
    fn a_link_without_a_scheme_gets_https() {
        for (text, url) in [
            (" example.com/tv/index.ts ", "https://example.com/tv/index.ts"),
            ("example.com:8443/tv.zip?token=1#top", "https://example.com:8443/tv.zip?token=1"),
            ("http://example.com/index.ts", "http://example.com/index.ts"),
        ] {
            assert_eq!(link(text).to_string(), url);
        }

        for text in ["", "https://", "my plugin.ts", "javascript:alert(1)"] {
            assert_eq!(InstallSource::parse_link(text), None, "{text}");
        }
    }

    #[test]
    fn a_link_leads_to_one_place_and_every_file_to_another() {
        let file = InstallSource::File("tv-1.0.zip".to_owned());

        assert!(link("example.com/a.ts").is_same_place(&link("https://example.com/a.ts#top")));
        assert!(!link("example.com/a.ts").is_same_place(&link("example.com/a.ts?v=2")));
        assert!(!link("example.com/a.ts").is_same_place(&file));
        assert!(file.is_same_place(&InstallSource::File("tv-1.1.zip".to_owned())));
    }

    #[test]
    fn logs_do_not_show_the_whole_link() {
        assert_eq!(format!("{:?}", link("example.com/a.ts?token=1")), "Link(Some(\"example.com\"))");
    }
}
