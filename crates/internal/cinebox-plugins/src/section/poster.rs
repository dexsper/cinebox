//! The picture of a card, for as long as its plugin is there and after that.

use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::answer::read_address;
use crate::host::to_hex;
use crate::host::web::is_tmdb_picture;

/// Where the picture of a card is. [`crate::Registry::image`] gives it.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Poster {
    /// At an http or https address, which may carry a token. In a box, because a `Url` takes much more place than a hash.
    Link(Box<Url>),

    /// Only in the cache: the address went away with the plugin.
    Kept(PictureHash),
}

/// Names a picture by its address and does not tell the address.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PictureHash(String);

impl PictureHash {
    pub(crate) fn of(url: &Url) -> Self {
        Self(to_hex(&Sha256::digest(url.as_str())))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Poster {
    /// `None` when `link` is no http or https address.
    #[must_use]
    pub fn parse(link: &str) -> Option<Self> {
        read_address("poster", link).ok().map(Self::from)
    }

    /// `None` for a picture that is only in the cache.
    #[must_use]
    pub fn link(&self) -> Option<&str> {
        match self {
            Self::Link(url) => Some(url.as_str()),
            Self::Kept(_) => None,
        }
    }

    pub(crate) fn hash(&self) -> PictureHash {
        match self {
            Self::Link(url) => PictureHash::of(url),
            Self::Kept(hash) => hash.clone(),
        }
    }

    /// What stays of it without the plugin: nothing that may be a token. Pictures of TMDB are open to everyone, so
    /// their addresses are good without the plugin too.
    pub(crate) fn outliving(&self) -> Self {
        match self {
            Self::Link(url) if is_open(url) => Self::from(without_query(url)),
            Self::Link(_) | Self::Kept(_) => Self::Kept(self.hash()),
        }
    }
}

impl From<Url> for Poster {
    fn from(url: Url) -> Self {
        Self::Link(Box::new(url))
    }
}

impl fmt::Debug for Poster {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Link(_) => "Link(..)",
            Self::Kept(_) => "Kept(..)",
        })
    }
}

fn is_open(url: &Url) -> bool {
    let has_login = !url.username().is_empty() || url.password().is_some();

    is_tmdb_picture(url) && !has_login
}

fn without_query(url: &Url) -> Url {
    let mut url = url.clone();
    url.set_query(None);
    url.set_fragment(None);

    url
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poster(link: &str) -> Poster {
        Poster::parse(link).unwrap()
    }

    #[test]
    fn only_a_web_address_is_a_link() {
        for link in ["1.jpg", "file:///etc/passwd", ""] {
            assert_eq!(Poster::parse(link), None, "{link}");
        }
    }

    #[test]
    fn without_the_plugin_a_picture_goes_by_the_same_hash() {
        let link = poster("https://cdn.example.com/1.jpg?token=hunter2");

        let kept = link.outliving();

        assert_eq!(kept, Poster::Kept(link.hash()));
        assert_eq!((kept.hash(), kept.link()), (link.hash(), None));
        assert_eq!(kept.outliving(), kept);
    }

    #[test]
    fn a_link_to_tmdb_stays_without_what_may_be_a_token() {
        let link = "https://image.tmdb.org/t/p/w500/a.jpg";

        let kept = poster(&format!("{link}?token=hunter2#hunter2")).outliving();

        assert_eq!(kept.link(), Some(link));
        assert!(matches!(poster("https://hunter2@image.tmdb.org/t/p/w500/a.jpg").outliving(), Poster::Kept(_)));
    }

    #[test]
    fn logs_do_not_show_the_link() {
        assert_eq!(format!("{:?}", poster("https://cdn.example.com/1.jpg?token=hunter2")), "Link(..)");
    }
}
