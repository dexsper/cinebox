use std::fmt;
use std::sync::Arc;

use cinebox_plugins::{FileKey, Quality, ReleaseKey, SourceFile, SourceId, Stream};

use crate::screens::torrents::TorrentFileRow;
use crate::services::jobs;
use crate::title::{TitleRef, card_key};

/// A release of a plugin's source, opened at one of its files.
#[derive(Debug, Clone)]
pub(crate) struct PluginPlay {
    pub source: SourceId,

    /// Key of the title, such as `movie:603`.
    pub card: String,

    /// Id of the release, or of the file for one that has none.
    pub release: String,

    pub files: Vec<TorrentFileRow>,

    /// One per row of `files`, in the same order.
    pub handles: Arc<[SourceFile]>,

    pub file_index: usize,

    pub start: f64,

    /// `None` until the plugin gave a link for the current file.
    pub stream: Option<Stream>,

    /// Id of the chosen quality; `None` plays the stream's own link.
    pub quality: Option<String>,
}

/// What the player opens.
#[derive(Clone, Copy)]
pub(crate) struct StreamLink<'a> {
    pub url: &'a str,
    pub audio_url: Option<&'a str>,
}

impl fmt::Debug for StreamLink<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Links may carry tokens.
        formatter.debug_struct("StreamLink").finish_non_exhaustive()
    }
}

impl PluginPlay {
    /// The file that a card of `title` plays by itself. It is no part of a release, so what the player keeps for a
    /// release goes by the id of the file.
    #[must_use]
    pub(crate) fn of_card(title: TitleRef<'_>, source: SourceId, file: SourceFile) -> Self {
        Self {
            source,
            card: card_key(title),
            release: file.id.clone(),
            files: vec![jobs::file_row(0, &file, None)],
            handles: Arc::from([file]),
            file_index: 0,
            start: 0.0,
            stream: None,
            quality: None,
        }
    }

    #[must_use]
    pub(crate) fn handle(&self) -> Option<&SourceFile> {
        self.handles.get(self.file_index)
    }

    #[must_use]
    pub(crate) fn is_live(&self) -> bool {
        self.stream.as_ref().is_some_and(|stream| stream.is_live)
    }

    /// `None` until the plugin gave a link. A quality that the stream no longer has gives the stream's own link.
    #[must_use]
    pub(crate) fn link(&self) -> Option<StreamLink<'_>> {
        let stream = self.stream.as_ref()?;

        let Some(quality) = self.chosen_quality() else {
            return Some(StreamLink { url: &stream.url, audio_url: stream.audio_url.as_deref() });
        };

        Some(StreamLink { url: &quality.url, audio_url: quality.audio_url.as_deref() })
    }

    /// The same play at another file, still without a link. `None` when there is no such file.
    #[must_use]
    pub(crate) fn at_file(&self, index: usize) -> Option<Self> {
        let start = self.files.get(index)?.timecode;

        Some(Self { file_index: index, start, stream: None, ..self.clone() })
    }

    /// Moves the start of the current file, which has not begun to play yet.
    pub(crate) fn start_at(&mut self, place: f64) {
        self.start = place;

        if let Some(file) = self.files.get_mut(self.file_index) {
            file.timecode = place;
        }
    }

    #[must_use]
    pub(crate) fn file_key(&self) -> Option<FileKey> {
        let file = self.handle()?;

        Some(FileKey { source: self.source.clone(), card: self.card.clone(), file: file.id.clone() })
    }

    #[must_use]
    pub(crate) fn release_key(&self) -> ReleaseKey {
        ReleaseKey { source: self.source.clone(), card: self.card.clone(), release: self.release.clone() }
    }

    #[must_use]
    pub(super) fn has_next(&self) -> bool {
        if self.is_live() {
            return false;
        }

        self.file_index + 1 < self.files.len()
    }

    #[must_use]
    pub(super) fn start_seconds(&self) -> f64 {
        if self.is_live() {
            return 0.0;
        }

        self.start
    }

    fn chosen_quality(&self) -> Option<&Quality> {
        let chosen = self.quality.as_deref()?;
        let stream = self.stream.as_ref()?;

        stream.qualities.iter().find(|quality| quality.id == chosen)
    }
}

#[cfg(test)]
mod tests {
    use cinebox_plugins::{PluginId, StreamKind};

    use super::*;
    use crate::screens::play::PlaySource;

    fn episode(number: u32, timecode: f64) -> TorrentFileRow {
        TorrentFileRow {
            id: 0,
            path: format!("episode-{number}"),
            length: 0,
            timecode,
            number,
            season: Some(1),
            episode: Some(number),
            title: format!("Episode {number}"),
            still_url: None,
            runtime_minutes: None,
            air_date: None,
        }
    }

    fn stream() -> Stream {
        let full_hd = Quality {
            id: String::from("1080"),
            title: String::from("1080p"),
            url: String::from("https://video.test/1080.mp4"),
            audio_url: Some(String::from("https://video.test/1080.m4a")),
        };

        Stream {
            url: String::from("https://video.test/own.mp4"),
            kind: StreamKind::File,
            headers: Vec::new(),
            audio_url: Some(String::from("https://video.test/own.m4a")),
            subtitles: Vec::new(),
            qualities: vec![full_hd],
            is_live: false,
        }
    }

    fn first_of_two_episodes() -> PluginPlay {
        let plugin = PluginId::parse("test.films").unwrap();

        PluginPlay {
            source: SourceId { plugin, source: String::from("main") },
            card: String::from("tv:1399"),
            release: String::from("dub"),
            files: vec![episode(1, 30.0), episode(2, 90.0)],
            handles: Arc::default(),
            file_index: 0,
            start: 30.0,
            stream: Some(stream()),
            quality: None,
        }
    }

    fn live_play() -> PluginPlay {
        let live = Stream { is_live: true, ..stream() };

        PluginPlay { stream: Some(live), ..first_of_two_episodes() }
    }

    #[test]
    fn plays_the_own_link_until_a_quality_is_chosen() {
        let play = first_of_two_episodes();

        let link = play.link().unwrap();

        assert_eq!(link.url, "https://video.test/own.mp4");
        assert_eq!(link.audio_url, Some("https://video.test/own.m4a"));
    }

    #[test]
    fn plays_the_chosen_quality_with_its_audio() {
        let play = PluginPlay { quality: Some(String::from("1080")), ..first_of_two_episodes() };

        let link = play.link().unwrap();

        assert_eq!(link.url, "https://video.test/1080.mp4");
        assert_eq!(link.audio_url, Some("https://video.test/1080.m4a"));
    }

    #[test]
    fn falls_back_to_the_own_link_when_the_chosen_quality_is_gone() {
        let play = PluginPlay { quality: Some(String::from("2160")), ..first_of_two_episodes() };

        let link = play.link().unwrap();

        assert_eq!(link.url, "https://video.test/own.mp4");
        assert_eq!(link.audio_url, Some("https://video.test/own.m4a"));
    }

    #[test]
    fn has_no_link_before_the_plugin_gave_one() {
        let play = PluginPlay { stream: None, ..first_of_two_episodes() };

        assert!(play.link().is_none());
    }

    #[test]
    fn another_file_starts_from_its_own_timecode() {
        let play = first_of_two_episodes();

        let next = play.at_file(1).unwrap();

        assert_eq!(next.file_index, 1);
        assert!((next.start - 90.0).abs() < f64::EPSILON);
    }

    #[test]
    fn another_file_needs_a_link_of_its_own() {
        let play = first_of_two_episodes();

        let next = play.at_file(1).unwrap();

        assert_eq!(next.stream, None);
    }

    #[test]
    fn another_file_keeps_the_chosen_quality() {
        let play = PluginPlay { quality: Some(String::from("1080")), ..first_of_two_episodes() };

        let next = play.at_file(1).unwrap();

        assert_eq!(next.quality.as_deref(), Some("1080"));
    }

    #[test]
    fn there_is_no_file_past_the_last_one() {
        let play = first_of_two_episodes();

        let next = play.at_file(2);

        assert!(next.is_none());
    }

    #[test]
    fn an_earlier_file_has_a_next_one() {
        let source = PlaySource::Plugin(Box::new(first_of_two_episodes()));

        assert!(source.has_next());
    }

    #[test]
    fn the_last_file_has_no_next_one() {
        let play = PluginPlay { file_index: 1, ..first_of_two_episodes() };
        let source = PlaySource::Plugin(Box::new(play));

        assert!(!source.has_next());
    }

    #[test]
    fn a_live_stream_has_no_next_file() {
        let source = PlaySource::Plugin(Box::new(live_play()));

        assert!(!source.has_next());
    }

    #[test]
    fn a_live_stream_starts_at_zero() {
        let source = PlaySource::Plugin(Box::new(live_play()));

        assert!(source.start_seconds().abs() < f64::EPSILON);
    }

    #[test]
    fn the_timecode_goes_to_the_current_file() {
        let mut source = PlaySource::Plugin(Box::new(first_of_two_episodes()));

        source.set_current_timecode(45.0);

        assert!((source.files()[0].timecode - 45.0).abs() < f64::EPSILON);
        assert!((source.files()[1].timecode - 90.0).abs() < f64::EPSILON);
    }
}
