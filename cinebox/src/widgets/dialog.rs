//! Centered pickers over the page, like a torrent's files and a title's
//! trailers: the panel, its size and its heading.

use egui::{Frame, Margin, Ui, Vec2};

use crate::platform::Compact;
use crate::theme::Theme;
use crate::widgets::text;

/// Room between the panel's edge and its content.
pub(crate) const MARGIN: i8 = 20;
const MIN_W: f32 = 720.0;
const MIN_H: f32 = 480.0;
/// The least room kept around the panel.
const EDGE: f32 = 64.0;
const SCREEN_SHARE: f32 = 0.72;
const SMALLEST: f32 = 320.0;
const HEADING_GAP: f32 = 12.0;
/// The share of the still a phone shows, as the player's playlist does.
const COMPACT_STILL_SCALE: f32 = 0.66;

pub(crate) fn frame(theme: &Theme, margin: Margin, radius: f32) -> Frame {
    Frame::new().inner_margin(margin).corner_radius(theme.rounding(radius)).fill(theme.panel_elevated)
}

/// The panel's content size on a screen of `screen`.
#[must_use]
pub(crate) fn size(screen: Vec2) -> Vec2 {
    let max = (screen - Vec2::splat(EDGE)).max(Vec2::splat(SMALLEST));

    Vec2::new(
        (screen.x * SCREEN_SHARE).clamp(MIN_W.min(max.x), max.x),
        (screen.y * SCREEN_SHARE).clamp(MIN_H.min(max.y), max.y),
    )
}

pub(crate) fn heading(ui: &mut Ui, theme: &Theme, title: &str) {
    ui.label(text::title(theme, title, theme.text_subtitle));
    ui.add_space(HEADING_GAP);
}

/// A row's still; a phone leaves the name beside it room.
#[must_use]
pub(crate) fn still_size(theme: &Theme, compact: Option<Compact>) -> Vec2 {
    let still = Vec2::new(theme.still_w, theme.still_h);
    if compact.is_some() {
        return still * COMPACT_STILL_SCALE;
    }

    still
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_min_size_inside_window() {
        let roomy = size(Vec2::new(1280.0, 800.0));
        assert!(roomy.x >= MIN_W);
        assert!(roomy.y >= MIN_H);
        assert!(roomy.x <= 1280.0 - EDGE);
        assert!(roomy.y <= 800.0 - EDGE);

        let tight = size(Vec2::new(800.0, 600.0));
        assert!(tight.x <= 800.0 - EDGE);
        assert!(tight.y <= 600.0 - EDGE);
        assert!(tight.x >= SMALLEST);
        assert!(tight.y >= SMALLEST);
    }
}
