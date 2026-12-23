mod plugin;

pub(crate) use plugin::PluginPlay;

use cinebox_core::{CatalogItem, MediaDetails, MediaKind, Section, TmdbId};

use crate::screens::torrents::TorrentFileRow;

/// Denormalized TMDB card so watch history never depends on the cache.
#[derive(Debug, Clone)]
pub(crate) struct WatchCard {
    pub kind: MediaKind,
    pub id: TmdbId,
    pub section: Section,
    pub title: String,
    pub poster_path: Option<String>,
    pub year: Option<u16>,
    pub vote: Option<f32>,
}

impl WatchCard {
    pub(crate) fn from_details(details: &MediaDetails) -> Self {
        Self {
            kind: details.kind,
            id: details.id,
            section: cinebox_tmdb::classify(details.kind, &details.genre_ids, details.original_language.as_deref()),
            title: details.title.clone(),
            poster_path: details.poster_path.clone(),
            year: details.year,
            vote: details.vote,
        }
    }

    pub(crate) fn item(&self) -> CatalogItem {
        CatalogItem {
            id: self.id,
            kind: self.kind,
            title: self.title.clone(),
            year: self.year,
            vote: self.vote,
            poster_path: self.poster_path.clone(),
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

pub(crate) struct PlayRequest {
    pub card: WatchCard,
    pub title: String,
    pub backdrop_path: Option<String>,
    pub source: PlaySource,
}
