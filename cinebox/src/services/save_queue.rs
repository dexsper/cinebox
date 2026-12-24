//! Writes to a database that nobody waits for when they are made.

use std::collections::VecDeque;
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use egui_async::bind::ASYNC_RUNTIME;
use futures_util::FutureExt as _;
use tokio::sync::Notify;
use tracing::error;

/// What one write puts on the disk.
pub(crate) trait Save: Clone + Send + 'static {
    /// The database it goes to.
    type Disk: Send + Sync + 'static;

    /// Logs a failure, because nobody else hears of it.
    fn save(&self, disk: &Self::Disk) -> impl Future<Output = ()> + Send;
}

/// What the disk may not have yet, the oldest first. One task writes it for as long as there is any, so all of it gets
/// there in the order it was given.
#[derive(Debug)]
pub(crate) struct SaveQueue<T> {
    shared: Arc<Shared<T>>,
}

#[derive(Debug)]
struct Shared<T> {
    unsaved: Mutex<VecDeque<T>>,
    emptied: Notify,
}

impl<T> SaveQueue<T> {
    fn with(unsaved: VecDeque<T>) -> Self {
        Self { shared: Arc::new(Shared { unsaved: Mutex::new(unsaved), emptied: Notify::new() }) }
    }

    /// As if the disk was busy with `value` for ever, or until [`Self::go_on`].
    #[cfg(test)]
    pub(crate) fn stuck_at(value: T) -> Self {
        Self::with(VecDeque::from([value]))
    }

    /// Ends once nothing is left to save: what was given before, and what is given while this waits, is on the disk or
    /// has failed to get there.
    pub(crate) async fn finish(&self) {
        loop {
            // Made before the look at the queue, or the end of the last write could come in between unnoticed.
            let emptied = self.shared.emptied.notified();

            if self.unsaved().is_empty() {
                return;
            }

            emptied.await;
        }
    }

    fn unsaved(&self) -> MutexGuard<'_, VecDeque<T>> {
        // Values are only added and removed whole, so a panic elsewhere leaves none half made.
        self.shared.unsaved.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T: Save> SaveQueue<T> {
    /// Does not wait for the disk.
    pub(crate) fn push(&self, disk: &Arc<T::Disk>, value: T) {
        let mut unsaved = self.unsaved();
        let is_saving = !unsaved.is_empty();
        unsaved.push_back(value);

        // Two tasks at once could write the values in the wrong order.
        if !is_saving {
            ASYNC_RUNTIME.spawn(save_in_order(Arc::clone(disk), self.clone()));
        }
    }

    /// The disk has time again: see [`Self::stuck_at`].
    #[cfg(test)]
    pub(crate) fn go_on(&self, disk: &Arc<T::Disk>) {
        ASYNC_RUNTIME.spawn(save_in_order(Arc::clone(disk), self.clone()));
    }

    /// The last of the values that `is_wanted` and that the disk may not have yet.
    pub(crate) fn last(&self, is_wanted: impl Fn(&T) -> bool) -> Option<T> {
        self.unsaved().iter().rfind(|value| is_wanted(value)).cloned()
    }

    /// The values that `is_wanted` and that the disk may not have yet, the oldest first.
    pub(crate) fn all(&self, is_wanted: impl Fn(&T) -> bool) -> Vec<T> {
        self.unsaved().iter().filter(|value| is_wanted(value)).cloned().collect()
    }

    fn first(&self) -> Option<T> {
        self.unsaved().front().cloned()
    }

    // In one step, or a value given in between would start a second task.
    fn next_after_saved(&self) -> Option<T> {
        let mut unsaved = self.unsaved();
        unsaved.pop_front();

        if unsaved.is_empty() {
            self.shared.emptied.notify_waiters();
        }

        unsaved.front().cloned()
    }
}

// Not derived: neither needs anything of `T`.
impl<T> Clone for SaveQueue<T> {
    fn clone(&self) -> Self {
        Self { shared: Arc::clone(&self.shared) }
    }
}

impl<T> Default for SaveQueue<T> {
    fn default() -> Self {
        Self::with(VecDeque::new())
    }
}

async fn save_in_order<T: Save>(disk: Arc<T::Disk>, queue: SaveQueue<T>) {
    let mut next = queue.first();

    while let Some(value) = next {
        // A panic that ended this task would leave the queue full, and whoever waits for it would wait for ever. The
        // value is not used again, and a database outlives a panic.
        let saving = AssertUnwindSafe(value.save(&disk)).catch_unwind();

        if saving.await.is_err() {
            error!("a write to a database broke off");
        }

        // Only now, so that the value is known all the time it is being written.
        next = queue.next_after_saved();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::db_block_on;

    type Numbers = tokio::sync::Mutex<Vec<u32>>;

    #[derive(Clone)]
    enum Step {
        Break,
        Write(u32),
    }

    impl Save for Step {
        type Disk = Numbers;

        async fn save(&self, disk: &Numbers) {
            match self {
                Self::Break => panic!("a write that breaks"),
                Self::Write(number) => disk.lock().await.push(*number),
            }
        }
    }

    #[test]
    fn a_write_that_breaks_does_not_hold_up_the_next_ones() {
        let disk = Arc::new(Numbers::default());
        let queue = SaveQueue::default();

        for step in [Step::Write(1), Step::Break, Step::Write(2)] {
            queue.push(&disk, step);
        }

        db_block_on(queue.finish());

        assert_eq!(*disk.blocking_lock(), [1, 2]);
    }

    #[test]
    fn a_queue_ends_after_the_write_it_was_busy_with() {
        let disk = Arc::new(Numbers::default());
        let queue = SaveQueue::stuck_at(Step::Write(1));
        queue.push(&disk, Step::Write(2));
        let end = ASYNC_RUNTIME.spawn({
            let queue = queue.clone();
            async move { queue.finish().await }
        });

        queue.go_on(&disk);
        db_block_on(end).unwrap();

        assert_eq!(*disk.blocking_lock(), [1, 2]);
    }
}
