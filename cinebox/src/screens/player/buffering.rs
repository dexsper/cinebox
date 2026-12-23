//! TorrServer preload wait: live percent meter + backdrop screen.

use std::sync::{Arc, Mutex, MutexGuard};

use cinebox_core::tmdb_image_url;
use cinebox_torrserver::PreloadEvent;
use egui::{Align2, CornerRadius, Rect, Ui, UiBuilder, pos2, vec2};
use egui_async::Bind;
use rust_i18n::t;

use crate::screens::title_pane::Look;
use crate::screens::torrents::TorrentFileRow;
use crate::services::Services;
use crate::services::images::ImageSlot;
use crate::services::jobs::JobError;
use crate::theme::{self, Theme};
use crate::widgets::backdrop;

/// How far the title is above the middle of the screen.
pub(super) const TITLE_RISE: f32 = 64.0;
/// How far the line under the title is above the middle of the screen.
pub(super) const STATUS_RISE: f32 = 24.0;
const SCRIM_T: f32 = 0.75;
const BAR_H: f32 = 6.0;

/// Live preload progress, written by the wait job, read by the UI.
/// A smaller sibling of the settings screen's `SpeedMeter`.
#[derive(Clone)]
pub(super) struct PreloadMeter {
    inner: Arc<Mutex<Live>>,
}

#[derive(Clone, Copy, Default)]
struct Live {
    percent: f64,
}

impl PreloadMeter {
    #[must_use]
    pub(super) fn new() -> Self {
        Self { inner: Arc::new(Mutex::new(Live::default())) }
    }

    fn lock(&self) -> MutexGuard<'_, Live> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn on_event(&self, event: PreloadEvent) {
        let PreloadEvent::Progress { percent, .. } = event;

        let mut live = self.lock();
        live.percent = percent.clamp(0.0, 100.0);
    }

    #[must_use]
    pub(super) fn percent(&self) -> f64 {
        self.lock().percent
    }
}

/// One in-flight preload wait plus everything needed to start playback after it.
pub(super) struct Buffering {
    pub card: crate::screens::play::WatchCard,
    pub title: String,
    pub backdrop_path: Option<String>,
    pub hash: String,
    pub files: Vec<TorrentFileRow>,
    pub file_index: usize,
    pub resume_at: f64,
    pub meter: PreloadMeter,
    pub job: Bind<(), JobError>,
}

/// The title's backdrop, dimmed, in place of the video.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wall<'a> {
    pub rect: Rect,
    pub backdrop_path: Option<&'a str>,
}

impl Wall<'_> {
    pub(super) fn paint(self, ui: &mut Ui, look: Look<'_>) {
        let Look { svc, theme } = look;
        ui.painter().rect_filled(self.rect, 0.0, theme.video_bg);

        let url = tmdb_image_url(self.backdrop_path, "w1280");
        if let ImageSlot::Ready(texture) = svc.images.backdrop(url.as_deref()) {
            let mut wall = ui.new_child(UiBuilder::new().max_rect(self.rect));
            backdrop::paint(&mut wall, texture, theme);
        }

        ui.painter().rect_filled(self.rect, 0.0, theme.overlay_at(SCRIM_T));
    }
}

/// Backdrop + dimming scrim + centered title / percent bar, in place of the video.
pub(super) fn paint(ui: &mut Ui, rect: Rect, svc: &Services, theme: &Theme, buffering: &Buffering) {
    let wall = Wall { rect, backdrop_path: buffering.backdrop_path.as_deref() };
    wall.paint(ui, Look { svc, theme });

    let percent = buffering.meter.percent();
    let center = rect.center();

    ui.painter().text(
        pos2(center.x, center.y - TITLE_RISE),
        Align2::CENTER_CENTER,
        &buffering.title,
        theme.title_font(theme.text_display),
        theme.title,
    );

    ui.painter().text(
        pos2(center.x, center.y - STATUS_RISE),
        Align2::CENTER_CENTER,
        t!("player.preloading").as_ref(),
        theme.ui_font(theme.text_body),
        theme.muted_bright,
    );

    let bar_w = (rect.width() * 0.4).clamp(240.0, 480.0).min(rect.width() - 32.0);

    let bar = Rect::from_center_size(pos2(center.x, center.y + 8.0), vec2(bar_w, BAR_H));
    ui.painter().rect_filled(bar, CornerRadius::same(3), theme.progress_track);

    let fraction = theme::fraction(percent / 100.0);
    if fraction > 0.0 {
        let mut fill = bar;
        fill.max.x = bar.left() + bar.width() * fraction;
        ui.painter().rect_filled(fill, CornerRadius::same(3), theme.progress_fill);
    }

    ui.painter().text(
        pos2(center.x, center.y + 40.0),
        Align2::CENTER_CENTER,
        format!("{percent:.0}%"),
        theme.ui_font(theme.text_section),
        theme.title,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_tracks_progress_events() {
        let meter = PreloadMeter::new();
        assert!(meter.percent().abs() < f64::EPSILON);

        meter.on_event(PreloadEvent::Progress { preloaded_bytes: 50, preload_size: 100, percent: 50.0 });

        assert!((meter.percent() - 50.0).abs() < f64::EPSILON);

        meter.on_event(PreloadEvent::Progress { preloaded_bytes: 500, preload_size: 100, percent: 500.0 });

        assert!((meter.percent() - 100.0).abs() < f64::EPSILON);
    }
}
