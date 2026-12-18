//! Playlist flyout: compact file rows (still, title, episode line, progress).

use egui::{Align, Ui, Vec2};

use crate::platform;
use crate::screens::torrents::{TorrentFileRow, season_episode_line};
use crate::services::Services;
use crate::theme::Theme;
use crate::widgets::text;
use crate::widgets::{focus, media_row, scroll};

const STILL_SCALE: f32 = 0.66;
const ROW_GAP: f32 = 6.0;
const VISIBLE_ROWS: f32 = 3.0;

/// The files of the torrent and the one playing.
#[derive(Clone, Copy)]
pub(super) struct Playlist<'a> {
    pub files: &'a [TorrentFileRow],
    pub current: usize,
}

/// How one file row is drawn this frame.
#[derive(Clone, Copy)]
struct RowLook {
    still: Vec2,
    is_current: bool,
    is_scroll_target: bool,
}

/// Rows for every file; clicking one returns its index.
///
/// `scroll_to_current` centers the current row once, then resets to `false`.
pub(super) fn paint(
    ui: &mut Ui,
    theme: &Theme,
    svc: &Services,
    playlist: Playlist<'_>,
    scroll_to_current: &mut bool,
) -> Option<usize> {
    let Playlist { files, current } = playlist;
    let mut jump = None;
    let row_h = theme.still_h * STILL_SCALE + 2.0 * media_row::MARGIN;
    let flyout_h = VISIBLE_ROWS * row_h + (VISIBLE_ROWS - 1.0) * ROW_GAP;
    // In hand the list is a sheet as tall as the screen.
    let is_sheet = platform::profile(ui.ctx()).is_handheld();
    let max_h = if is_sheet { ui.available_height() } else { flyout_h };
    let still = Vec2::new(theme.still_w * STILL_SCALE, theme.still_h * STILL_SCALE);

    // The scroll widget's bottom fade paints in `panel_fill`; match the flyout.
    ui.visuals_mut().panel_fill = theme.panel_elevated;

    scroll::vertical_capped(ui, "player-playlist-scroll", max_h, |ui| {
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        for (index, file) in files.iter().enumerate() {
            let is_current = index == current;
            let look = RowLook { still, is_current, is_scroll_target: is_current && *scroll_to_current };
            if file_row(ui, theme, svc, file, look) {
                jump = Some(index);
            }
        }
    });

    *scroll_to_current = false;

    jump
}

fn file_row(ui: &mut Ui, theme: &Theme, svc: &Services, file: &TorrentFileRow, look: RowLook) -> bool {
    let id = ui.id().with(("player-playlist-file", file.id));
    let still = || svc.images.slot(file.still_url.as_deref());

    let row = media_row::Look { id, still: look.still, is_selected: look.is_current };
    let response = media_row::show(ui, theme, row, still, |ui| {
        ui.label(text::plain(&file.title, theme.text_section, theme.title));

        if let Some(line) = episode_line(file) {
            ui.label(text::note(theme, line));
        }

        media_row::progress(ui, theme, file.progress());
    });

    if look.is_scroll_target {
        response.scroll_to_me(Some(Align::Center));
    }

    if look.is_current {
        focus::prefer(&response);
    }

    response.clicked()
}

fn episode_line(file: &TorrentFileRow) -> Option<String> {
    let season = file.season?;

    Some(season_episode_line(season, file.episode))
}
