//! Files modal and per-file rows.

use cinebox_core::MediaKind;
use egui::{Align, CornerRadius, Frame, Id, Layout, Modal, RichText, Sense, Ui, Vec2};
use rust_i18n::t;

use super::state::{FilesPane, ReadyFiles, TorrentFileRow, TorrentState, season_episode_line};
use crate::platform::{self, Compact};
use crate::services::Services;
use crate::theme::Theme;
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::{self, button, focus, poster, scroll};

/// The share of the still a phone shows, as the player's playlist does.
const COMPACT_STILL_SCALE: f32 = 0.66;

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
    let size = files_modal_size(screen);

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
    Frame::new()
        .inner_margin(egui::Margin::same(20))
        .corner_radius(theme.rounding(theme.radius_dialog))
        .fill(theme.panel_elevated)
}

/// The title and the files under it.
fn files_page(ui: &mut Ui, state: &mut TorrentState, svc: &Services, theme: &Theme) -> FilesOutcome {
    let mut outcome = FilesOutcome::default();
    ui.label(
        RichText::new(t!("torrents.files").as_ref()).font(theme.title_font(theme.text_subtitle)).color(theme.title),
    );
    ui.add_space(12.0);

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
        ui.label(RichText::new(t!("torrents.no_playable").as_ref()).color(theme.muted));
        return None;
    }

    if files.resume_id.is_some() && files.selected_id == files.resume_id {
        ui.label(RichText::new(t!("torrents.started").as_ref()).size(theme.text_caption).color(theme.ok));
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
                ui.label(
                    RichText::new(format!("{} {}", t!("media.season"), file.season.unwrap_or(1)))
                        .size(theme.text_small)
                        .color(theme.muted),
                );
                last_season = Some(file.season);
            }

            let selected = files.selected_id == Some(file.id);
            let row_id = ui.id().with(("torrent-file", file.id));
            let idle = if selected { theme.card_selected } else { theme.panel };

            let bg = button::fill_for_hover(ui, row_id, idle, theme.widget_hover);

            let shown = Frame::new().fill(bg).corner_radius(6).inner_margin(12.0).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    poster::rounded_image(ui, still_size(theme, media.compact), theme, || {
                        let poster = || svc.images.poster_path(media.poster_path, svc.settings.tmdb.poster_size);

                        svc.images.slot(file.still_url.as_deref()).or_else(poster)
                    });

                    ui.vertical(|ui| {
                        ui.set_min_width(ui.available_width());
                        title_line(ui, theme, file, media.compact);

                        if serial {
                            let season = file.season.unwrap_or(1);
                            let mut line = season_episode_line(season, file.episode);
                            if file.episode.is_none() {
                                line = format!("{line}  ·  {}", file.number);
                            }

                            ui.label(RichText::new(line).size(theme.text_small).color(theme.muted));
                        }

                        if let Some(air) = file.air_date.as_deref() {
                            ui.label(RichText::new(air).size(theme.text_caption).color(theme.muted));
                        }

                        ui.add_space(6.0);
                        progress(ui, file.progress(), theme);
                    });
                });
            });

            let response = button::click_rect(ui, row_id, shown.response.rect);
            let reveal = selected && files.reveal_selected;
            if reveal {
                shown.response.scroll_to_me(Some(Align::Center));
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
    let title = RichText::new(&file.title).size(theme.text_section).color(theme.title);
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

/// The episode still; a phone leaves the name beside it room.
fn still_size(theme: &Theme, compact: Option<Compact>) -> Vec2 {
    let still = Vec2::new(theme.still_w, theme.still_h);
    if compact.is_some() {
        return still * COMPACT_STILL_SCALE;
    }

    still
}

fn progress(ui: &mut Ui, value: f32, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), theme.progress_track);

    if value > 0.0 {
        let mut fill = rect;
        fill.max.x = rect.left() + rect.width() * value.clamp(0.0, 1.0);
        ui.painter().rect_filled(fill, CornerRadius::same(3), theme.progress_fill);
    }
}

const FILES_MODAL_MIN_W: f32 = 720.0;
const FILES_MODAL_MIN_H: f32 = 480.0;
const FILES_MODAL_EDGE: f32 = 64.0;

pub(super) fn files_modal_size(screen: Vec2) -> Vec2 {
    let max = (screen - Vec2::splat(FILES_MODAL_EDGE)).max(Vec2::splat(320.0));
    Vec2::new(
        (screen.x * 0.72).clamp(FILES_MODAL_MIN_W.min(max.x), max.x),
        (screen.y * 0.72).clamp(FILES_MODAL_MIN_H.min(max.y), max.y),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::torrents::state::{TorrentFileRow, test_row};

    #[test]
    fn files_modal_keeps_min_size_inside_window() {
        let size = files_modal_size(Vec2::new(1280.0, 800.0));
        assert!(size.x >= FILES_MODAL_MIN_W);
        assert!(size.y >= FILES_MODAL_MIN_H);
        assert!(size.x <= 1280.0 - FILES_MODAL_EDGE);
        assert!(size.y <= 800.0 - FILES_MODAL_EDGE);

        let tight = files_modal_size(Vec2::new(800.0, 600.0));
        assert!(tight.x <= 800.0 - FILES_MODAL_EDGE);
        assert!(tight.y <= 600.0 - FILES_MODAL_EDGE);
        assert!(tight.x >= 320.0);
        assert!(tight.y >= 320.0);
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
}
