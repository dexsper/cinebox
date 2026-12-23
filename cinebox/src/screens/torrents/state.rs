//! Torrent explorer state.

use cinebox_core::{MediaDetails, MediaKind, QualityBand, TmdbId};
use cinebox_indexer::{SortMode, TorrentFilter, TorrentHit, filtered_hits, sort_hits};
use cinebox_torrserver::AddSpec;

use crate::i18n::errors::UserError;
use crate::screens::files::{FileList, FilesPane};
use crate::screens::title_pane::MovieBits;
use crate::widgets::lazy_rows::LazyRows;

#[derive(Debug, Clone)]
pub(crate) enum TorrentHits {
    Loading,
    Ready(Vec<TorrentHit>),
    Failed(UserError),
}

#[derive(Debug, Clone)]
pub(crate) struct TorrentState {
    pub kind: MediaKind,
    pub id: TmdbId,
    pub movie: MovieBits,
    pub year: Option<u16>,
    pub runtime_minutes: Option<u32>,
    pub hits: TorrentHits,
    pub filter: TorrentFilter,
    pub sort: SortMode,
    pub files: FilesPane,
    pub pick_gen: u64,
    pub pending_add: Option<AddSpec>,
    /// The (sort, filter) pair `visible` was computed for; `None` = dirty.
    pub view_key: Option<(SortMode, TorrentFilter)>,
    /// Indices into sorted `hits` that pass the current filter.
    pub visible: Vec<usize>,
    pub rows: LazyRows,
}

impl TorrentState {
    pub(crate) fn from_details(details: &MediaDetails, default_quality: &[QualityBand]) -> Self {
        Self {
            kind: details.kind,
            id: details.id,
            movie: MovieBits::from_details(details),
            year: details.year,
            runtime_minutes: details.runtime_minutes,
            hits: TorrentHits::Loading,
            filter: TorrentFilter { quality: default_quality.to_vec(), ..TorrentFilter::default() },
            sort: SortMode::Popular,
            files: FilesPane::Closed,
            pick_gen: 0,
            pending_add: None,
            view_key: None,
            visible: Vec::new(),
            rows: LazyRows::default(),
        }
    }

    pub(crate) fn matches(&self, kind: MediaKind, id: TmdbId) -> bool {
        self.kind == kind && self.id == id
    }

    pub(crate) fn file_list(&mut self) -> FileList<'_> {
        let poster_path = self.movie.poster_path.as_deref();

        FileList { kind: self.kind, poster_path, files: &mut self.files, has_sizes: true }
    }

    /// Replace the hit list and mark the sorted/filtered view dirty.
    pub(crate) fn set_hits(&mut self, hits: TorrentHits) {
        self.hits = hits;
        self.view_key = None;
    }

    /// Promote hits whose magnet is in local play history. Does not refetch.
    pub(crate) fn mark_local_hashes(&mut self, hashes: &[String]) {
        if hashes.is_empty() {
            return;
        }

        let TorrentHits::Ready(hits) = &mut self.hits else {
            return;
        };

        for hit in hits.iter_mut() {
            hit.mark_local(hashes);
        }

        // `local_rank` participates in the sort order.
        self.view_key = None;
    }

    /// Re-sort `hits` and recompute `visible`, but only when the hit list,
    /// sort mode, or filters actually changed since the last call.
    pub(crate) fn apply_filter_sort(&mut self) {
        let TorrentHits::Ready(hits) = &mut self.hits else {
            self.view_key = None;
            self.visible.clear();
            return;
        };

        let current = self.view_key.as_ref().is_some_and(|(sort, filter)| *sort == self.sort && *filter == self.filter);

        if current {
            return;
        }

        sort_hits(hits, self.kind, self.sort);
        self.visible = filtered_hits(hits, &self.filter).map(|(index, _)| index).collect();

        self.view_key = Some((self.sort, self.filter.clone()));
        self.rows.reset();
    }
}
