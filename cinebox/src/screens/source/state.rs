//! What the page of a source knows about the title it is open for.

use std::sync::Arc;

use cinebox_core::MediaDetails;
use cinebox_plugins::{Release, SourceFile, SourceId};
use rust_i18n::t;

use super::list::{ReleaseView, Releases};
use crate::app::nav::MediaRef;
use crate::i18n::errors::UserError;
use crate::screens::files::{FileList, FilesPane};
use crate::screens::play::{PlayRequest, PlaySource, PluginPlay, WatchCard};
use crate::screens::source_popup::PickedSource;
use crate::screens::title_pane::{MovieBits, TitlePane};
use crate::services::jobs::{self, OpenTarget, ReleaseFiles};
use crate::services::plugins::SourceEntry;
use crate::widgets::lazy_rows::LazyRows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListStep {
    Ahead,
    Passed,
}

#[derive(Debug)]
pub(super) struct SourceState {
    pub picked: PickedSource,

    pub releases: Releases,

    release_rows: LazyRows,

    /// The release opened last, for Retry.
    pub opened: Option<Release>,

    pub files: FilesPane,

    /// One per row of `files`, in the same order.
    handles: Arc<[SourceFile]>,

    card: WatchCard,

    movie: MovieBits,

    runtime_minutes: Option<u32>,

    list_step: ListStep,
}

impl ListStep {
    // One release leaves nothing to choose from.
    fn is_skipped(self, release_count: usize) -> bool {
        self == Self::Ahead && release_count == 1
    }
}

impl SourceState {
    #[must_use]
    pub(super) fn new(details: &MediaDetails, picked: PickedSource) -> Self {
        Self {
            picked,
            releases: Releases::Loading,
            release_rows: LazyRows::default(),
            opened: None,
            files: FilesPane::Closed,
            handles: Arc::default(),
            card: WatchCard::from_details(details),
            movie: MovieBits::from_details(details),
            runtime_minutes: details.runtime_minutes,
            list_step: ListStep::Ahead,
        }
    }

    /// The page is opened again for the same title and source.
    pub(super) fn reopen(&mut self, details: &MediaDetails, picked: PickedSource) {
        self.picked = picked;
        self.card = WatchCard::from_details(details);
        self.movie = MovieBits::from_details(details);
        self.runtime_minutes = details.runtime_minutes;

        if matches!(self.releases, Releases::Failed(_)) {
            self.releases = Releases::Loading;
        }

        if !self.files.is_open() {
            self.list_step = ListStep::Ahead;
        }
    }

    /// Takes the texts of this source from `entries`.
    pub(super) fn rename(&mut self, entries: Vec<SourceEntry>) {
        let renamed = entries.into_iter().find(|entry| entry.id == self.picked.entry.id);
        if let Some(entry) = renamed {
            self.picked.entry = entry;
        }
    }

    #[must_use]
    pub(super) fn source(&self) -> &SourceId {
        &self.picked.entry.id
    }

    #[must_use]
    pub(super) fn is_for(&self, media: MediaRef) -> bool {
        self.card.kind == media.kind && self.card.id == media.id
    }

    #[must_use]
    pub(super) fn card_key(&self) -> String {
        jobs::card_key(self.card.kind, self.card.id)
    }

    #[must_use]
    pub(super) fn target(&self) -> OpenTarget {
        OpenTarget { kind: self.card.kind, id: self.card.id, runtime_minutes: self.runtime_minutes }
    }

    #[must_use]
    pub(super) fn title_pane(&self) -> TitlePane<'_> {
        TitlePane { kind: self.card.kind, id: self.card.id, movie: &self.movie }
    }

    pub(super) fn show_releases(&mut self, releases: Vec<Release>) {
        self.releases = Releases::Ready(releases);
        self.release_rows.reset();
    }

    #[must_use]
    pub(super) fn release_view(&mut self) -> ReleaseView<'_> {
        let source_title = &self.picked.entry.title;

        ReleaseView { source_title, releases: &self.releases, rows: &mut self.release_rows }
    }

    pub(super) fn file_list(&mut self) -> FileList<'_> {
        let poster_path = self.movie.poster_path.as_deref();

        FileList { kind: self.card.kind, poster_path, files: &mut self.files, has_sizes: false }
    }

    #[must_use]
    pub(super) fn release(&self, index: usize) -> Option<&Release> {
        match &self.releases {
            Releases::Ready(releases) => releases.get(index),
            Releases::Loading | Releases::Failed(_) => None,
        }
    }

    #[must_use]
    pub(super) fn has_single_release(&self) -> bool {
        match &self.releases {
            Releases::Ready(releases) => releases.len() == 1,
            Releases::Loading | Releases::Failed(_) => false,
        }
    }

    /// The only release, to open without a choice. `None` from the second call on, until the page is opened again.
    pub(super) fn take_single_release(&mut self) -> Option<Release> {
        let Releases::Ready(releases) = &self.releases else { return None };

        let step = std::mem::replace(&mut self.list_step, ListStep::Passed);
        if !step.is_skipped(releases.len()) {
            return None;
        }

        releases.first().cloned()
    }

    pub(super) fn show_files(&mut self, opened: ReleaseFiles) {
        let ReleaseFiles { rows, handles } = opened;

        if rows.files.is_empty() {
            self.files = FilesPane::Failed(UserError::new(t!("sources.no_files")));
            return;
        }

        self.handles = handles;
        self.files = FilesPane::Ready(rows);
    }

    /// Id of the only file of the open release.
    #[must_use]
    pub(super) fn single_file(&self) -> Option<i32> {
        let [file] = self.files.ready()?.files.as_slice() else { return None };

        Some(file.id)
    }

    /// `None` when no such file is open.
    #[must_use]
    pub(super) fn play_request(&self, file_id: i32) -> Option<PlayRequest> {
        let ready = self.files.ready()?;
        let file_index = ready.files.iter().position(|file| file.id == file_id)?;
        let file = ready.files.get(file_index)?;

        let play = PluginPlay {
            source: self.source().clone(),
            card: self.card_key(),
            release: ready.key.clone(),
            files: ready.files.clone(),
            handles: Arc::clone(&self.handles),
            file_index,
            start: file.timecode,
            stream: None,
            quality: None,
        };

        Some(PlayRequest {
            card: self.card.clone(),
            title: file.title.clone(),
            backdrop_path: self.movie.backdrop_path.clone(),
            source: PlaySource::Plugin(Box::new(play)),
        })
    }

    /// The open files take the timecodes, unless `play` was of another release.
    pub(super) fn take_progress(&mut self, play: &PluginPlay) {
        let is_same_title = play.source == *self.source() && play.card == self.card_key();
        if !is_same_title {
            return;
        }

        let FilesPane::Ready(ready) = &mut self.files else { return };

        if ready.key == play.release {
            ready.take_progress(&play.files, play.file_index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_release_skips_the_list() {
        let is_skipped = ListStep::Ahead.is_skipped(1);

        assert!(is_skipped);
    }

    #[test]
    fn a_list_that_was_shown_is_not_skipped() {
        let is_skipped = ListStep::Passed.is_skipped(1);

        assert!(!is_skipped);
    }

    #[test]
    fn several_releases_wait_for_a_choice() {
        let is_skipped = ListStep::Ahead.is_skipped(2);

        assert!(!is_skipped);
    }
}
