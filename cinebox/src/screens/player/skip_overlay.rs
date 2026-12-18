//! The skip-segment banner: Cancel beside Skip, which counts down when auto-skip is armed.

use std::borrow::Cow;

use cinebox_skip::SegmentType;
use rust_i18n::t;

use super::banner::{Banner, Countdown, Landing};
use super::skip::SkipState;

/// `None` while no segment plays or its banner was dismissed.
pub(super) fn banner(skip: &SkipState, now: f64) -> Option<Banner<'static>> {
    let active = skip.active.as_ref().filter(|active| !active.is_dismissed)?;
    let share = active.countdown_frac(now);
    let countdown = active.countdown_started_at.map(|_| Countdown { share, is_running: true });

    Some(Banner {
        id: "player-skip-banner",
        action: skip_caption(active.ty),
        countdown,
        landing: Landing::Action,
        has_enter_shortcut: true,
    })
}

fn skip_caption(ty: SegmentType) -> Cow<'static, str> {
    match ty {
        SegmentType::Intro => t!("player.skip_intro"),
        SegmentType::Recap => t!("player.skip_recap"),
        SegmentType::Credits => t!("player.skip_credits"),
        SegmentType::Preview => t!("player.skip_preview"),
    }
}
