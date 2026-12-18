//! Sleep timer chrome: the menu of choices, and the banner counting down to the pause.

use std::time::Duration;

use cinebox_player::format_clock;
use egui::Ui;
use rust_i18n::t;

use super::banner::{Banner, Countdown, Landing};
use super::menu_row::{self, Choice};
use super::sleep::{SleepChoice, WARNING};
use crate::i18n;
use crate::theme::{self, Theme};

const SECS_PER_MINUTE: u64 = 60;
const MINUTES_PER_HOUR: u32 = 60;

/// Read-only inputs of the menu for one frame.
#[derive(Debug, Clone, Copy)]
pub(super) struct MenuView {
    pub choice: SleepChoice,
    /// Before the pause the picked choice makes.
    pub left: Option<Duration>,
    /// Playback left in the file.
    pub file_left: Option<Duration>,
}

/// The choice clicked this frame.
pub(super) fn menu(ui: &mut Ui, theme: &Theme, view: MenuView) -> Option<SleepChoice> {
    let mut clicked = None;

    for choice in SleepChoice::ALL {
        let is_selected = choice == view.choice;
        let label = choice_label(choice);
        let note = left_note(choice, view, is_selected);
        let row = Choice { label: &label, note: note.as_deref(), is_selected };

        if menu_row::choice(ui, theme, &row) {
            clicked = Some(choice);
        }
    }

    clicked
}

/// Shown in the last [`WARNING`] before the pause: Cancel turns the timer
/// off, the action pauses at once. `left` is `None` while the timer is off;
/// the countdown stands still while playback is paused.
pub(super) fn banner(left: Option<Duration>, is_paused: bool) -> Option<Banner<'static>> {
    let left = left.filter(|left| *left <= WARNING)?;
    let run = 1.0 - left.as_secs_f64() / WARNING.as_secs_f64();

    Some(Banner {
        id: "player-sleep-banner",
        action: t!("player.sleep.pause_in", time = format_clock(left.as_secs_f64().ceil())),
        countdown: Some(Countdown { share: theme::fraction(run), is_running: !is_paused }),
        landing: Landing::Cancel,
        has_enter_shortcut: false,
    })
}

fn choice_label(choice: SleepChoice) -> String {
    match choice {
        SleepChoice::Off => t!("player.sleep.off").into_owned(),
        SleepChoice::After(after) => after_label(after),
        SleepChoice::EndOfFile => t!("player.sleep.end_of_video").into_owned(),
    }
}

/// `1 hour` for whole hours, `45 minutes` otherwise.
fn after_label(after: Duration) -> String {
    let minutes = u32::try_from(after.as_secs() / SECS_PER_MINUTE).unwrap_or(u32::MAX);

    if minutes.is_multiple_of(MINUTES_PER_HOUR) {
        return i18n::format_sleep_hours(minutes / MINUTES_PER_HOUR);
    }

    i18n::format_sleep_minutes(minutes)
}

/// The time left: always under the file's end, under a countdown once picked.
fn left_note(choice: SleepChoice, view: MenuView, is_selected: bool) -> Option<String> {
    let left = match choice {
        SleepChoice::Off => None,
        SleepChoice::After(_) => view.left.filter(|_| is_selected),
        SleepChoice::EndOfFile => view.file_left,
    }?;
    let minutes = u32::try_from(left.as_secs().div_ceil(SECS_PER_MINUTE)).unwrap_or(u32::MAX);

    Some(i18n::format_runtime(minutes))
}
