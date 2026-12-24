//! What the sources of plugins are asked about.

use cinebox_core::MediaDetails;
use cinebox_plugins::Title;

use crate::screens::title_pane::MovieBits;
use crate::services::jobs;
use crate::services::plugins::{Plugins, SourceEntry};
use crate::title::{PluginCard, TitleRef};

/// A title that sources may have, as its page knows it.
#[derive(Debug, Clone, Copy)]
pub(crate) enum SourceTitle<'a> {
    Tmdb(&'a MediaDetails),

    /// Only its own plugin knows it, so nobody else is asked, and there are no torrents of it.
    Card(&'a PluginCard),
}

impl<'a> SourceTitle<'a> {
    #[must_use]
    pub(crate) fn id(self) -> TitleRef<'a> {
        match self {
            Self::Tmdb(details) => TitleRef::Tmdb { kind: details.kind, id: details.id },
            Self::Card(card) => TitleRef::from(card),
        }
    }

    /// What a source gets to look for it.
    #[must_use]
    pub(crate) fn wanted(self) -> Title {
        match self {
            Self::Tmdb(details) => jobs::source_title(details),
            Self::Card(card) => jobs::card_title(card),
        }
    }

    /// Those that may have it.
    #[must_use]
    pub(crate) fn sources(self, plugins: &Plugins) -> Vec<SourceEntry> {
        match self {
            Self::Tmdb(_) => plugins.sources(),
            Self::Card(card) => plugins.sources_of(&card.plugin),
        }
    }

    #[must_use]
    pub(crate) fn has_torrents(self) -> bool {
        match self {
            Self::Tmdb(_) => true,
            Self::Card(_) => false,
        }
    }

    #[must_use]
    pub(crate) fn bits(self) -> MovieBits {
        match self {
            Self::Tmdb(details) => MovieBits::from_details(details),
            Self::Card(card) => MovieBits::from_card(card),
        }
    }

    #[must_use]
    pub(crate) fn runtime_minutes(self) -> Option<u32> {
        match self {
            Self::Tmdb(details) => details.runtime_minutes,
            Self::Card(_) => None,
        }
    }
}

impl<'a> From<&'a MediaDetails> for SourceTitle<'a> {
    fn from(details: &'a MediaDetails) -> Self {
        Self::Tmdb(details)
    }
}

impl<'a> From<&'a PluginCard> for SourceTitle<'a> {
    fn from(card: &'a PluginCard) -> Self {
        Self::Card(card)
    }
}
