//! Files modal and per-file rows.

use cinebox_core::MediaKind;
use egui::{Align, Frame, Id, Layout, Margin, Modal, RichText, Ui};
use rust_i18n::t;

use super::state::{FilesPane, ReadyFiles, TorrentFileRow, TorrentState, season_episode_line};
use crate::platform::{self, Compact};
use crate::services::Services;
use crate::theme::Theme;
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::text;
use crate::widgets::{self, dialog, focus, media_row, scroll};

/// What the user did in the files modal this frame.
#[derive(Debug, Default)]
pub(super) struct FilesOutcome {
    pub pick_file: Option<i32>,
    pub error_choice: Option<ErrorChoice>,
    pub is_closed: bool,
}

pub(super) fn files_modal(
    ctx: &egui::Context,
    state: &mut TorrentState,
    svc: &Services,
    theme: &Theme,
) -> FilesOutcome {
    let mut outcome = FilesOutcome::default();
    let screen = ctx.content_rect().size();
    let size = dialog::size(screen);

    let modal = Modal::new(Id::new("torrent-files")).backdrop_color(theme.overlay).frame(panel_frame(theme));
    let shown = modal.show(ctx, |ui| {
        ui.set_min_size(size);
        ui.set_max_size(size);
        outcome = files_page(ui, state, svc, theme);
    });

    // Not `should_close`: Escape is the app's Back, which closes this itself.
    outcome.is_closed = shown.backdrop_response.clicked();
    outcome
}

/// On a phone the files take the list's place until Back, on the modal's
/// panel so the rows sit on the same fill as everywhere else.
pub(super) fn files_panel(ui: &mut Ui, state: &mut TorrentState, svc: &Services, theme: &Theme) -> FilesOutcome {
    let panel = panel_frame(theme).show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        files_page(ui, state, svc, theme)
    });

    panel.inner
}

fn panel_frame(theme: &Theme) -> Frame {
    dialog::frame(theme, Margin::same(dialog::MARGIN), theme.radius_dialog)
}

/// The title and the files under it.
fn files_page(ui: &mut Ui, state: &mut TorrentState, svc: &Services, theme: &Theme) -> FilesOutcome {
    let mut outcome = FilesOutcome::default();
    dialog::heading(ui, theme, t!("torrents.files").as_ref());

    match &mut state.files {
        FilesPane::Closed | FilesPane::Loading => {
            widgets::page_spinner(ui, theme);
        }
        FilesPane::Failed(error) => {
            outcome.error_choice = error_page(ui, theme, error);
        }
        FilesPane::Ready(files) => {
            let compact = platform::compact(ui.ctx());
            let media = FileListMedia { kind: state.kind, poster_path: state.movie.poster_path.as_deref(), compact };
            outcome.pick_file = file_list(ui, media, files, svc, theme);
        }
    }

    outcome
}

#[derive(Clone, Copy)]
struct FileListMedia<'a> {
    kind: MediaKind,
    poster_path: Option<&'a str>,
    compact: Option<Compact>,
}

/// The id of the file picked this frame.
fn file_list(
    ui: &mut Ui,
    media: FileListMedia<'_>,
    files: &mut ReadyFiles,
    svc: &Services,
    theme: &Theme,
) -> Option<i32> {
    if files.files.is_empty() {
        widgets::empty_page(ui, theme, t!("torrents.no_playable").as_ref(), None);
        return None;
    }

    if files.resume_id.is_some() && files.selected_id == files.resume_id {
        ui.label(super::started_mark(theme));
    }

    let serial = media.kind == MediaKind::Tv;
    let mut revealed = false;
    let mut picked = None;

    scroll::vertical(ui, ("torrent-files", files.hash.as_str()), |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let mut last_season: Option<Option<u32>> = None;
        let show_headers = serial && files.files.iter().any(|file| file.season.is_some());
        for file in &files.files {
            if show_headers && last_season != Some(file.season) {
                ui.label(text::note(theme, format!("{} {}", t!("media.season"), file.season.unwrap_or(1))));
                last_season = Some(file.season);
            }

            let selected = files.selected_id == Some(file.id);
            let row_id = ui.id().with(("torrent-file", file.id));
            let still_size = dialog::still_size(theme, media.compact);
            let look = media_row::Look { id: row_id, still: still_size, is_selected: selected };
            let still = || {
                let poster = || svc.images.poster_path(media.poster_path, svc.settings.tmdb.poster_size);

                svc.images.slot(file.still_url.as_deref()).or_else(poster)
            };

            let response = media_row::show(ui, theme, look, still, |ui| {
                title_line(ui, theme, file, media.compact);

                if serial {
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
            });

            let reveal = selected && files.reveal_selected;
            if reveal {
                response.scroll_to_me(Some(Align::Center));
                focus::enter_popup(&response);
                revealed = true;
            }

            if response.clicked() {
                picked = Some(file.id);
            }
        }
    });

    if revealed {
        files.reveal_selected = false;
    }

    picked
}

/// The file's name with its size: on one line on the TV and the desktop, on a
/// phone the name wraps and the size goes under it.
fn title_line(ui: &mut Ui, theme: &Theme, file: &TorrentFileRow, compact: Option<Compact>) {
    let title = text::plain(&file.title, theme.text_section, theme.title);
    let size = RichText::new(cinebox_indexer::format_bytes(file.length)).color(theme.muted_bright);
    if compact.is_some() {
        ui.label(title);
        ui.label(size.size(theme.text_small));
        return;
    }

    ui.horizontal(|ui| {
        ui.label(title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(size);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::torrents::state::{TorrentFileRow, test_row};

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
}
