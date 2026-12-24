mod plugin;

pub(crate) use plugin::PluginPlay;

use cinebox_core::{CatalogItem, MediaDetails, Section};
use cinebox_plugins::CardShape;

use crate::screens::torrents::TorrentFileRow;
use crate::title::{PluginCard, PosterRef, TitleCard, TitleRef};

/// Denormalized card of a title so watch history never depends on the cache.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WatchCard {
    /// Its marks and its history are in `cinebox.sqlite`.
    Tmdb { item: CatalogItem, section: Section },

    /// Its marks and its history are in `plugins.sqlite`.
    Plugin(Box<PluginCard>),
}

impl WatchCard {
    pub(crate) fn from_details(details: &MediaDetails) -> Self {
        let item = CatalogItem {
            id: details.id,
            kind: details.kind,
            title: details.title.clone(),
            year: details.year,
            vote: details.vote,
            poster_path: details.poster_path.clone(),
        };

        Self::Tmdb { item, section: section_of(details) }
    }

    #[must_use]
    pub(crate) fn id(&self) -> TitleRef<'_> {
        match self {
            Self::Tmdb { item, .. } => TitleRef::from(item),
            Self::Plugin(card) => TitleRef::from(card.as_ref()),
        }
    }

    #[must_use]
    pub(crate) fn title(&self) -> &str {
        match self {
            Self::Tmdb { item, .. } => &item.title,
            Self::Plugin(card) => &card.title,
        }
    }

    #[must_use]
    pub(crate) fn poster(&self) -> Option<PosterRef<'_>> {
        match self {
            Self::Tmdb { item, .. } => item.poster_path.as_deref().map(PosterRef::Tmdb),
            Self::Plugin(card) => card.poster(),
        }
    }

    /// The poster as a path of TMDB. `None` also for a picture that is not there.
    #[must_use]
    pub(crate) fn poster_path(&self) -> Option<&str> {
        match self.poster()? {
            PosterRef::Tmdb(path) => Some(path),
            PosterRef::Plugin { .. } => None,
        }
    }

    #[must_use]
    pub(crate) fn shape(&self) -> CardShape {
        match self {
            Self::Tmdb { .. } => CardShape::Poster,
            Self::Plugin(card) => card.shape,
        }
    }
}

impl From<&WatchCard> for TitleCard {
    fn from(card: &WatchCard) -> Self {
        match card {
            WatchCard::Tmdb { item, .. } => Self::Tmdb(item.clone()),
            WatchCard::Plugin(card) => Self::Plugin(card.clone()),
        }
    }
}

/// Stream origin for [`PlayRequest`].
#[derive(Debug, Clone)]
pub(crate) enum PlaySource {
    Torrent { hash: String, files: Vec<TorrentFileRow>, file_index: usize, start: f64 },
    Youtube { video_url: String, audio_url: Option<String>, http_header_fields: Vec<String> },
    Plugin(Box<PluginPlay>),
}

impl PlaySource {
    #[must_use]
    pub(crate) fn is_youtube(&self) -> bool {
        matches!(self, Self::Youtube { .. })
    }

    #[must_use]
    pub(crate) fn torrent_hash(&self) -> Option<&str> {
        match self {
            Self::Torrent { hash, .. } => Some(hash.as_str()),
            Self::Youtube { .. } | Self::Plugin(_) => None,
        }
    }

    #[must_use]
    pub(crate) fn plugin(&self) -> Option<&PluginPlay> {
        match self {
            Self::Plugin(play) => Some(play),
            Self::Torrent { .. } | Self::Youtube { .. } => None,
        }
    }

    pub(crate) fn plugin_mut(&mut self) -> Option<&mut PluginPlay> {
        match self {
            Self::Plugin(play) => Some(play),
            Self::Torrent { .. } | Self::Youtube { .. } => None,
        }
    }

    #[must_use]
    pub(crate) fn is_live(&self) -> bool {
        self.plugin().is_some_and(PluginPlay::is_live)
    }

    #[must_use]
    pub(crate) fn files(&self) -> &[TorrentFileRow] {
        match self {
            Self::Torrent { files, .. } => files,
            Self::Youtube { .. } => &[],
            Self::Plugin(play) => &play.files,
        }
    }

    #[must_use]
    pub(crate) fn file_index(&self) -> usize {
        match self {
            Self::Torrent { file_index, .. } => *file_index,
            Self::Youtube { .. } => 0,
            Self::Plugin(play) => play.file_index,
        }
    }

    #[must_use]
    pub(crate) fn has_next(&self) -> bool {
        match self {
            Self::Torrent { files, file_index, .. } => file_index + 1 < files.len(),
            Self::Youtube { .. } => false,
            Self::Plugin(play) => play.has_next(),
        }
    }

    #[must_use]
    pub(crate) fn start_seconds(&self) -> f64 {
        match self {
            Self::Torrent { start, .. } => *start,
            Self::Youtube { .. } => 0.0,
            Self::Plugin(play) => play.start_seconds(),
        }
    }

    pub(crate) fn set_current_timecode(&mut self, time: f64) {
        let (files, file_index) = match self {
            Self::Torrent { files, file_index, .. } => (files, *file_index),
            Self::Youtube { .. } => return,
            Self::Plugin(play) => (&mut play.files, play.file_index),
        };

        let Some(file) = files.get_mut(file_index) else {
            return;
        };

        file.timecode = time;
    }
}

/// What the app knows of a title when its playback starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayOrigin {
    /// Its page was open, so the request tells everything.
    Page,

    /// Only a card of it was on the screen. The player finds out the rest by itself: where the title was left and, for
    /// one of TMDB, its details.
    Card,
}

pub(crate) struct PlayRequest {
    pub card: WatchCard,
    pub title: String,
    pub backdrop_path: Option<String>,
    pub source: PlaySource,
    pub origin: PlayOrigin,
}

#[must_use]
pub(crate) fn section_of(details: &MediaDetails) -> Section {
    cinebox_tmdb::classify(details.kind, &details.genre_ids, details.original_language.as_deref())
}
