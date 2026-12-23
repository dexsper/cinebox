//! The files of a release: the modal, the phone's panel and the rows.

use cinebox_core::MediaKind;
use egui::{Align, Context, Frame, Id, Layout, Margin, Modal, Response, RichText, Ui};
use rust_i18n::t;

use crate::i18n::errors::UserError;
use crate::platform;
use crate::screens::title_pane::Look;
use crate::theme::{self, Theme};
use crate::widgets::lazy_rows::LazyRows;
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::text;
use crate::widgets::{self, dialog, focus, media_row, scroll};

#[derive(Debug, Clone)]
pub(crate) struct TorrentFileRow {
    pub id: i32,
    pub path: String,
    pub length: u64,
    pub timecode: f64,
    pub number: u32,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub title: String,
    pub still_url: Option<String>,
    pub runtime_minutes: Option<u32>,
    pub air_date: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ReadyFiles {
    /// The release the files are of.
    pub key: String,

    pub files: Vec<TorrentFileRow>,

    pub resume_id: Option<i32>,

    pub selected_id: Option<i32>,

    /// Scroll to the selected file once and, with a D-pad, focus it.
    pub reveal_selected: bool,

    /// One per file.
    rows: LazyRows,
}

#[derive(Debug, Clone)]
pub(crate) enum FilesPane {
    Closed,
    Loading,
    Failed(UserError),
    Ready(ReadyFiles),
}

/// The files to show and the title they are of.
#[derive(Debug)]
pub(crate) struct FileList<'a> {
    pub kind: MediaKind,

    pub poster_path: Option<&'a str>,

    pub files: &'a mut FilesPane,

    /// `false` for the release of a plugin, which does not tell them.
    pub has_sizes: bool,
}

/// What the user did in the files modal this frame.
#[derive(Debug, Default)]
pub(crate) struct FilesOutcome {
    pub pick_file: Option<i32>,
    pub error_choice: Option<ErrorChoice>,
    pub is_closed: bool,
}

struct ReadyList<'a> {
    kind: MediaKind,
    poster_path: Option<&'a str>,
    files: &'a mut ReadyFiles,
    has_sizes: bool,
}

/// What the rows of one list have in common.
#[derive(Clone, Copy)]
struct RowContext<'a> {
    poster_path: Option<&'a str>,
    is_serial: bool,
    has_sizes: bool,
    selected_id: Option<i32>,
    look: Look<'a>,
}

struct TitleLine<'a> {
    title: &'a str,
    size: Option<String>,
}

impl TorrentFileRow {
    #[must_use]
    pub(crate) fn progress(&self) -> f32 {
        if self.timecode <= 0.0 {
            return 0.0;
        }

        let Some(minutes) = self.runtime_minutes.filter(|minutes| *minutes > 0) else {
            return 0.0;
        };

        let duration = f64::from(minutes) * 60.0;

        theme::fraction(self.timecode / duration)
    }
}

impl ReadyFiles {
    pub(crate) fn from_rows(key: String, files: Vec<TorrentFileRow>) -> Self {
        let resume_id = resume_id(&files);
        let rows = LazyRows::default();

        Self { key, files, resume_id, selected_id: resume_id, reveal_selected: resume_id.is_some(), rows }
    }

    /// Takes the timecodes of `played` as if the list were opened again, but on `played[stopped]`.
    pub(crate) fn take_progress(&mut self, played: &[TorrentFileRow], stopped: usize) {
        for file in &mut self.files {
            if let Some(seen) = played.iter().find(|seen| seen.id == file.id) {
                file.timecode = seen.timecode;
            }
        }

        let files = std::mem::take(&mut self.files);
        *self = Self::from_rows(std::mem::take(&mut self.key), files);

        let Some(last) = played.get(stopped) else {
            return;
        };

        self.selected_id = Some(last.id);
        self.reveal_selected = true;
    }
}

impl FilesPane {
    #[must_use]
    pub(crate) fn is_open(&self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub(crate) fn close(&mut self) {
        *self = Self::Closed;
    }

    #[must_use]
    pub(crate) fn ready(&self) -> Option<&ReadyFiles> {
        match self {
            Self::Ready(files) => Some(files),
            Self::Closed | Self::Loading | Self::Failed(_) => None,
        }
    }
}

/// The last file in list order that has progress.
fn resume_id(files: &[TorrentFileRow]) -> Option<i32> {
    let started = files.iter().rev().find(|file| file.timecode > 0.0);

    started.map(|file| file.id)
}

/// "Season N · Episode M" line shared by the files modal and player playlist.
#[must_use]
pub(crate) fn season_episode_line(season: u32, episode: Option<u32>) -> String {
    let line = format!("{} {season}", t!("media.season"));

    let Some(episode) = episode else {
        return line;
    };

    format!("{line}  ·  {} {episode}", t!("media.episode"))
}

/// The mark on a release or a file the user has begun watching.
pub(crate) fn started_mark(theme: &Theme) -> RichText {
    text::plain(t!("torrents.started").as_ref(), theme.text_caption, theme.ok)
}

fn panel_frame(theme: &Theme) -> Frame {
    dialog::frame(theme, Margin::same(dialog::MARGIN), theme.radius_dialog)
}

pub(crate) fn files_modal(ctx: &Context, list: FileList<'_>, look: Look<'_>) -> FilesOutcome {
    let theme = look.theme;
    let mut outcome = FilesOutcome::default();
    let screen = ctx.content_rect().size();
    let size = dialog::size(screen);

    let modal = Modal::new(Id::new("torrent-files")).backdrop_color(theme.overlay).frame(panel_frame(theme));
    let shown = modal.show(ctx, |ui| {
        ui.set_min_size(size);
        ui.set_max_size(size);
        outcome = files_page(ui, list, look);
    });

    // Not `should_close`: Escape is the app's Back, which closes this itself.
    outcome.is_closed = shown.backdrop_response.clicked();

    outcome
}

/// On a phone the files take the list's place until Back, on the modal's panel for the same fill under the rows.
pub(crate) fn files_panel(ui: &mut Ui, list: FileList<'_>, look: Look<'_>) -> FilesOutcome {
    let panel = panel_frame(look.theme).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        files_page(ui, list, look)
    });

    panel.inner
}

/// The title and the files under it.
fn files_page(ui: &mut Ui, list: FileList<'_>, look: Look<'_>) -> FilesOutcome {
    let theme = look.theme;
    let FileList { kind, poster_path, files, has_sizes } = list;
    let mut outcome = FilesOutcome::default();
    dialog::heading(ui, theme, t!("torrents.files").as_ref());

    match files {
        FilesPane::Closed | FilesPane::Loading => {
            widgets::page_spinner(ui, theme);
        }
        FilesPane::Failed(error) => {
            outcome.error_choice = error_page(ui, theme, error);
        }
        FilesPane::Ready(files) => {
            let ready = ReadyList { kind, poster_path, files, has_sizes };
            outcome.pick_file = file_list(ui, ready, look);
        }
    }

    outcome
}

fn size_label(file: &TorrentFileRow, has_sizes: bool) -> Option<String> {
    has_sizes.then(|| cinebox_indexer::format_bytes(file.length))
}

/// The file's name with its size: on one line, or on a phone the size under the name, which wraps.
fn title_line(ui: &mut Ui, theme: &Theme, line: TitleLine<'_>) {
    let title = text::plain(line.title, theme.text_section, theme.title);
    let size = line.size.map(|size| RichText::new(size).color(theme.muted_bright));

    if platform::compact(ui.ctx()).is_some() {
        ui.label(title);

        if let Some(size) = size {
            ui.label(size.size(theme.text_small));
        }

        return;
    }

    ui.horizontal(|ui| {
        ui.label(title);

        let Some(size) = size else { return };

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(size);
        });
    });
}

fn file_row_id(ui: &Ui, file: &TorrentFileRow) -> Id {
    ui.id().with(("torrent-file", file.id))
}

fn file_row(ui: &mut Ui, context: RowContext<'_>, file: &TorrentFileRow) -> Response {
    let RowContext { poster_path, is_serial, has_sizes, selected_id, look } = context;
    let Look { svc, theme } = look;
    let is_selected = selected_id == Some(file.id);
    let still_size = dialog::still_size(theme, platform::compact(ui.ctx()));
    let row_look = media_row::Look { id: file_row_id(ui, file), still: still_size, is_selected };
    let still = || {
        let poster = || svc.images.poster_path(poster_path, svc.settings.tmdb.poster_size);

        svc.images.slot(file.still_url.as_deref()).or_else(poster)
    };

    media_row::show(ui, theme, row_look, still, |ui| {
        let size = size_label(file, has_sizes);
        title_line(ui, theme, TitleLine { title: &file.title, size });

        if is_serial {
            let season = file.season.unwrap_or(1);
            let mut line = season_episode_line(season, file.episode);
            if file.episode.is_none() {
                line = format!("{line}  ·  {}", file.number);
            }

            ui.label(text::note(theme, line));
        }

        if let Some(air) = file.air_date.as_deref() {
            ui.label(text::caption(theme, air));
        }

        media_row::progress(ui, theme, file.progress());
    })
}

/// The id of the file picked this frame.
fn file_list(ui: &mut Ui, list: ReadyList<'_>, look: Look<'_>) -> Option<i32> {
    let theme = look.theme;
    let ReadyList { kind, poster_path, files, has_sizes } = list;

    if files.files.is_empty() {
        widgets::empty_page(ui, theme, t!("torrents.no_playable").as_ref(), None);
        return None;
    }

    if files.resume_id.is_some() && files.selected_id == files.resume_id {
        ui.label(started_mark(theme));
    }

    let is_serial = kind == MediaKind::Tv;
    let context = RowContext { poster_path, is_serial, has_sizes, selected_id: files.selected_id, look };
    let ReadyFiles { key, files, selected_id, reveal_selected, rows, .. } = files;
    let mut revealed = false;
    let mut picked = None;

    scroll::vertical(ui, ("torrent-files", key.as_str()), |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let show_headers = is_serial && files.iter().any(|file| file.season.is_some());
        let focused = ui.memory(egui::Memory::focused);
        let selected_row = files.iter().position(|file| Some(file.id) == *selected_id);
        let focused_row = focused.and_then(|id| files.iter().position(|file| file_row_id(ui, file) == id));
        let keep = if *reveal_selected { selected_row } else { focused_row };

        rows.show(ui, files.len(), keep, |ui, index| {
            let file = &files[index];
            let before = index.checked_sub(1).map(|before| files[before].season);
            if show_headers && before != Some(file.season) {
                ui.label(text::note(theme, format!("{} {}", t!("media.season"), file.season.unwrap_or(1))));
            }

            let response = file_row(ui, context, file);

            let reveal = *reveal_selected && *selected_id == Some(file.id);
            if reveal {
                response.scroll_to_me(Some(Align::Center));
                focus::enter_popup(&response);
                revealed = true;
            }

            if response.clicked() {
                picked = Some(file.id);
            }
        });
    });

    if revealed {
        *reveal_selected = false;
    }

    picked
}

#[cfg(test)]
pub(crate) fn test_row(id: i32) -> TorrentFileRow {
    TorrentFileRow {
        id,
        path: format!("{id}.mkv"),
        length: 1,
        timecode: 0.0,
        number: id.unsigned_abs(),
        season: None,
        episode: None,
        title: id.to_string(),
        still_url: None,
        runtime_minutes: None,
        air_date: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: i32, timecode: f64) -> TorrentFileRow {
        TorrentFileRow { timecode, ..test_row(id) }
    }

    #[test]
    fn ready_files_scrolls_to_resume_once() {
        let started = TorrentFileRow { timecode: 60.0, ..test_row(7) };

        let with_resume = ReadyFiles::from_rows(String::from("hash"), vec![started]);
        assert!(with_resume.reveal_selected);
        assert_eq!(with_resume.selected_id, Some(7));

        let fresh = ReadyFiles::from_rows(String::from("hash"), Vec::new());
        assert!(!fresh.reveal_selected);
        assert!(fresh.selected_id.is_none());
    }

    #[test]
    fn take_progress_resumes_a_pick_where_the_player_stopped() {
        let mut ready = ReadyFiles::from_rows(String::from("hash"), vec![row(1, 100.0)]);
        ready.take_progress(&[row(1, 900.0)], 0);

        assert_eq!(ready.files[0].timecode, 900.0);
    }

    #[test]
    fn take_progress_moves_the_resume_point_to_the_next_started_file() {
        let mut ready = ReadyFiles::from_rows(String::from("hash"), vec![row(1, 100.0), row(2, 0.0)]);

        ready.take_progress(&[row(1, 100.0), row(2, 50.0)], 1);

        assert_eq!(ready.selected_id, Some(2));
    }

    #[test]
    fn take_progress_selects_an_earlier_file_watched_again() {
        let mut ready = ReadyFiles::from_rows(String::from("hash"), vec![row(1, 100.0), row(2, 50.0)]);

        ready.take_progress(&[row(1, 300.0), row(2, 50.0)], 0);

        assert_eq!(ready.selected_id, Some(1));
        assert!(ready.reveal_selected);
    }

    #[test]
    fn an_empty_file_of_a_torrent_shows_its_size() {
        let empty = TorrentFileRow { length: 0, ..test_row(1) };

        let size = size_label(&empty, true);

        assert_eq!(size.as_deref(), Some("0 B"));
    }

    #[test]
    fn a_file_without_a_known_size_shows_none() {
        let file = test_row(1);

        let size = size_label(&file, false);

        assert_eq!(size, None);
    }
}
