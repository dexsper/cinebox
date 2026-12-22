//! The right to run a plugin, and what is left of it when the plugin cannot be ended.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::OwnedSemaphorePermit;

/// How many threads were given up and still run.
#[derive(Debug, Clone, Default)]
pub(crate) struct LostThreads(Arc<AtomicUsize>);

/// The right of one thread to run a plugin. It lasts until the thread ends.
#[derive(Debug)]
pub(crate) struct Permit {
    // `None` once the thread was given up. It counts among the lost ones then.
    place: Option<OwnedSemaphorePermit>,

    lost_threads: LostThreads,
}

impl LostThreads {
    pub(crate) fn count(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl Permit {
    pub(crate) fn new(place: OwnedSemaphorePermit, lost_threads: LostThreads) -> Self {
        Self { place: Some(place), lost_threads }
    }

    /// Lets another plugin take the place, although the thread may go on.
    pub(crate) fn give_up(&mut self) {
        let Some(place) = self.place.take() else { return };

        // Before the place is free, or whoever takes it would not know about this thread yet.
        self.lost_threads.0.fetch_add(1, Ordering::SeqCst);
        drop(place);
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        if self.place.is_none() {
            self.lost_threads.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
}
