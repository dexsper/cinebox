//! Sleep timer: pauses playback after a chosen time or where the file ends,
//! and lets the screen go dark until playback resumes.

use std::time::{Duration, Instant};

use super::skip::Playhead;

/// How long before the pause its banner counts down.
pub(super) const WARNING: Duration = Duration::from_mins(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SleepChoice {
    Off,
    /// After this much playback.
    After(Duration),
    /// Where the file playing ends, instead of moving on to the next one.
    EndOfFile,
}

impl SleepChoice {
    /// In the order the menu lists them.
    pub(super) const ALL: [Self; 8] = [
        Self::Off,
        Self::After(Duration::from_mins(10)),
        Self::After(Duration::from_mins(15)),
        Self::After(Duration::from_mins(20)),
        Self::After(Duration::from_mins(30)),
        Self::After(Duration::from_mins(45)),
        Self::After(Duration::from_hours(1)),
        Self::EndOfFile,
    ];
}

#[derive(Debug, Clone, Copy)]
enum Mode {
    Off,
    After {
        picked: Duration,
        /// Playback left before the pause.
        left: Duration,
        /// When `left` was last counted down; `None` while nothing plays.
        counted_at: Option<Instant>,
    },
    EndOfFile,
}

/// The screen as the timer leaves it.
#[derive(Debug, Clone, Copy)]
enum Screen {
    Kept,
    /// Let go by the timer, whose pause has yet to show in the playback.
    Released,
    /// Dark until playback resumes.
    Asleep,
    /// Play was pressed: the next frame keeps the screen on, paused or not.
    Waking,
}

#[derive(Debug)]
pub(super) struct SleepTimer {
    mode: Mode,
    screen: Screen,
}

impl Default for SleepTimer {
    fn default() -> Self {
        Self { mode: Mode::Off, screen: Screen::Kept }
    }
}

impl SleepTimer {
    #[must_use]
    pub(super) fn choice(&self) -> SleepChoice {
        match self.mode {
            Mode::Off => SleepChoice::Off,
            Mode::After { picked, .. } => SleepChoice::After(picked),
            Mode::EndOfFile => SleepChoice::EndOfFile,
        }
    }

    #[must_use]
    pub(super) fn is_on(&self) -> bool {
        !matches!(self.mode, Mode::Off)
    }

    /// The file's end pauses instead of moving on to the next file.
    #[must_use]
    pub(super) fn waits_for_end(&self) -> bool {
        matches!(self.mode, Mode::EndOfFile)
    }

    /// The file's end does not move on to the next file: the timer waits for
    /// it, or has paused playback and nobody resumed it yet.
    #[must_use]
    pub(super) fn holds_next(&self) -> bool {
        let is_asleep = matches!(self.screen, Screen::Released | Screen::Asleep);

        self.waits_for_end() || is_asleep
    }

    /// Starts the countdown over, or turns the timer off.
    pub(super) fn set(&mut self, choice: SleepChoice) {
        self.mode = match choice {
            SleepChoice::Off => Mode::Off,
            SleepChoice::After(picked) => Mode::After { picked, left: picked, counted_at: None },
            SleepChoice::EndOfFile => Mode::EndOfFile,
        };
    }

    /// Counts the playback up to `now` off the time left; `true` once it is used up.
    pub(super) fn count(&mut self, is_playing: bool, now: Instant) -> bool {
        let Mode::After { left, counted_at, .. } = &mut self.mode else { return false };

        if !is_playing {
            *counted_at = None;
            return false;
        }

        if let Some(since) = counted_at.replace(now) {
            *left = left.saturating_sub(now.saturating_duration_since(since));
        }

        left.is_zero()
    }

    /// Time before the pause; `None` while off, or while the file's length is unknown.
    #[must_use]
    pub(super) fn left(&self, playhead: Playhead, speed: f64) -> Option<Duration> {
        match self.mode {
            Mode::Off => None,
            Mode::After { left, .. } => Some(left),
            Mode::EndOfFile => file_left(playhead, speed),
        }
    }

    /// The time ran out: the timer turns off and the screen may go dark.
    pub(super) fn fire(&mut self) {
        self.mode = Mode::Off;
        self.screen = Screen::Released;
    }

    /// The viewer pressed play. It wakes the screen without waiting to see
    /// playback unpaused: on the last frame mpv pauses again at once, and
    /// the end must then move on to the next file.
    pub(super) fn on_resume(&mut self) {
        if matches!(self.screen, Screen::Released | Screen::Asleep) {
            self.screen = Screen::Waking;
        }
    }

    /// Fed the pause state every frame. `true` once, when playback resumes
    /// after the timer's pause: the screen is to stay on again.
    pub(super) fn wakes(&mut self, is_paused: bool) -> bool {
        match self.screen {
            Screen::Released if is_paused => {
                self.screen = Screen::Asleep;
                false
            }
            Screen::Asleep if !is_paused => {
                self.screen = Screen::Kept;
                true
            }
            Screen::Waking => {
                self.screen = Screen::Kept;
                true
            }
            Screen::Kept | Screen::Released | Screen::Asleep => false,
        }
    }
}

/// Playback left in the file at `speed`; `None` until its length is known.
#[must_use]
pub(super) fn file_left(playhead: Playhead, speed: f64) -> Option<Duration> {
    if playhead.duration_secs <= 0.0 || speed <= 0.0 {
        return None;
    }

    let file_secs = (playhead.duration_secs - playhead.time_secs).max(0.0);

    Duration::try_from_secs_f64(file_secs / speed).ok()
}
