//! Measures how long JavaScript runs without a pause, and ends a plugin that never pauses.

use std::cell::Cell;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use super::StopReason;

/// What the thread of a plugin and the app see of each other while the thread is busy.
#[derive(Debug, Default)]
pub(super) struct Pulse {
    // `None` between two ticks. Replaced whole, so a poisoned lock still holds a valid value.
    tick_began: Mutex<Option<Instant>>,

    // Guards no other memory, so every access is `Relaxed`.
    is_stopping: AtomicBool,
}

/// Shared by the engine, which asks whether to go on, and [`Ticked`], which knows when the current tick began.
#[derive(Clone)]
pub(super) struct Watchdog {
    budget: Duration,
    pulse: Arc<Pulse>,
    is_hung: Rc<Cell<bool>>,
}

/// The whole life of a plugin. Every poll is a tick: it runs all the JavaScript there is to run until it has to wait.
pub(super) struct Ticked<F> {
    pub(super) life: Pin<Box<F>>,
    pub(super) watchdog: Watchdog,
}

impl Pulse {
    fn tick_began(&self) -> MutexGuard<'_, Option<Instant>> {
        self.tick_began.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Zero while the plugin waits for something.
    pub(super) fn busy_for(&self) -> Duration {
        self.tick_began().map_or(Duration::ZERO, |began| began.elapsed())
    }

    /// The code that runs is interrupted at its next step.
    pub(super) fn stop(&self) {
        self.is_stopping.store(true, Ordering::Relaxed);
    }
}

impl Watchdog {
    pub(super) fn new(budget: Duration, pulse: Arc<Pulse>) -> Self {
        Self { budget, pulse, is_hung: Rc::default() }
    }

    /// Called by the engine every few thousand steps. After `true` it unwinds and no code of the plugin can catch it.
    pub(super) fn must_interrupt(&self) -> bool {
        if self.pulse.busy_for() > self.budget {
            self.is_hung.set(true);
        }

        self.verdict().is_some()
    }

    pub(super) fn verdict(&self) -> Option<StopReason> {
        if self.is_hung.get() {
            return Some(StopReason::Hung);
        }

        self.pulse.is_stopping.load(Ordering::Relaxed).then_some(StopReason::Closed)
    }
}

impl<F: Future<Output = StopReason>> Future for Ticked<F> {
    type Output = StopReason;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<StopReason> {
        *self.watchdog.pulse.tick_began() = Some(Instant::now());
        let outcome = self.life.as_mut().poll(context);
        *self.watchdog.pulse.tick_began() = None;

        // An interrupted engine is in no state to go on, whatever it answered.
        self.watchdog.verdict().map_or(outcome, Poll::Ready)
    }
}
