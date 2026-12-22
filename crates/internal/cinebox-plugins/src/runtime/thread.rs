//! The thread of a plugin as others see it: whether it has ended, and what to do when it never will.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::timeout;

use super::StopReason;
use super::permit::Permit;
use super::ticks::Pulse;

/// Some functions of the engine go on for years without a look at the budget, such as `join` on an object that claims a
/// huge length. A thread that is this much over its budget is in one of them.
const HANG_GRACE: Duration = Duration::from_secs(2);

/// Shared by the thread and the [`super::Runner`] that leads to it.
#[derive(Debug)]
pub(super) struct PluginThread {
    pub(super) pulse: Arc<Pulse>,

    /// The longest tick before the thread is given up.
    patience: Duration,

    end: watch::Sender<Option<StopReason>>,

    // `None` once the thread has ended. Only taken out, so a poisoned lock still holds a valid value.
    permit: Mutex<Option<Permit>>,
}

/// Held by the thread itself. Dropping it is the news that the thread has ended.
pub(super) struct Ending {
    reason: StopReason,
    thread: Arc<PluginThread>,
}

impl PluginThread {
    /// `budget` is what the engine allows a tick before it interrupts the code.
    pub(super) fn new(permit: Permit, budget: Duration) -> Self {
        Self {
            pulse: Arc::default(),
            patience: budget + HANG_GRACE,
            end: watch::Sender::new(None),
            permit: Mutex::new(Some(permit)),
        }
    }

    fn permit(&self) -> MutexGuard<'_, Option<Permit>> {
        self.permit.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `None` until the thread has ended or was given up.
    pub(super) fn stop_reason(&self) -> Option<StopReason> {
        self.end.borrow().clone()
    }

    /// Only the first reason counts: a thread that was given up may still end by itself.
    fn tell(&self, reason: StopReason) {
        self.end.send_if_modified(|end| {
            let is_news = end.is_none();

            if is_news {
                *end = Some(reason);
            }

            is_news
        });
    }

    /// Go on as if the thread had ended. It gets no work any more, and ends as soon as the engine lets it.
    pub(super) fn give_up(&self, reason: StopReason) {
        self.pulse.stop();

        if let Some(permit) = self.permit().as_mut() {
            permit.give_up();
        }

        self.tell(reason);
    }

    async fn end_within(&self, limit: Duration) -> Option<StopReason> {
        let mut end = self.end.subscribe();
        let told = timeout(limit, end.wait_for(Option::is_some)).await.ok()?;

        // An error means that the sender is gone, and `self` holds it.
        told.ok()?.clone()
    }

    /// Waits until the thread has ended, or is stuck and given up.
    pub(super) async fn ended(&self) -> StopReason {
        loop {
            let patience_left = self.patience.saturating_sub(self.pulse.busy_for());

            if let Some(reason) = self.end_within(patience_left).await {
                return reason;
            }

            if self.pulse.busy_for() >= self.patience {
                tracing::warn!("a plugin hung in a place where it cannot be stopped, its thread goes on alone");
                self.give_up(StopReason::Hung);
            }
        }
    }
}

impl Ending {
    /// `Crashed` is the reason until [`Self::tell`] gives another one, so a panic is not taken for an ordinary end.
    pub(super) fn new(thread: Arc<PluginThread>) -> Self {
        Self { reason: StopReason::Crashed, thread }
    }

    pub(super) fn tell(mut self, reason: StopReason) {
        self.reason = reason;
    }
}

impl Drop for Ending {
    fn drop(&mut self) {
        // Before the news, or whoever hears them would find the place still taken.
        drop(self.thread.permit().take());

        self.thread.tell(self.reason.clone());
    }
}
