//! What a plugin hears of its file, one event after another.

use cinebox_plugins::ProgressEvent;
use egui_async::bind::ASYNC_RUNTIME;
use futures_util::future::BoxFuture;
use tokio::sync::mpsc::{self, Receiver, Sender};
use tracing::warn;

const MAX_WAITING: usize = 32;
// Left free by the positions, so that a slow plugin still hears of the start and the stop.
const EDGE_PLACES: usize = 16;

type Call = BoxFuture<'static, ()>;

/// Tells the events in the order they came. What waits is still told after the queue is dropped.
#[derive(Debug)]
pub(super) struct PluginEvents {
    calls: Sender<Call>,
}

async fn tell_in_order(mut waiting: Receiver<Call>) {
    while let Some(call) = waiting.recv().await {
        call.await;
    }
}

impl PluginEvents {
    pub(super) fn new() -> Self {
        let (calls, waiting) = mpsc::channel(MAX_WAITING);
        ASYNC_RUNTIME.spawn(tell_in_order(waiting));

        Self { calls }
    }

    /// Does not wait: `call` tells the plugin of `event` once the calls before it are over.
    pub(super) fn push(&self, event: ProgressEvent, call: impl Future<Output = ()> + Send + 'static) {
        // The next position says more than the one dropped here.
        let is_replaceable = event == ProgressEvent::Position;
        if is_replaceable && self.calls.capacity() <= EDGE_PLACES {
            return;
        }

        if let Err(error) = self.calls.try_send(Box::pin(call)) {
            warn!(%error, ?event, "a plugin is too slow to hear of its file");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::services::db_block_on;

    /// A queue that tells nothing until it is finished.
    struct Held {
        events: PluginEvents,
        waiting: Receiver<Call>,
        heard: Arc<Mutex<Vec<ProgressEvent>>>,
    }

    impl Held {
        fn new() -> Self {
            let (calls, waiting) = mpsc::channel(MAX_WAITING);

            Self { events: PluginEvents { calls }, waiting, heard: Arc::default() }
        }

        fn push(&self, event: ProgressEvent) {
            let heard = Arc::clone(&self.heard);

            self.events.push(event, async move { heard.lock().unwrap().push(event) });
        }

        fn finish(self) -> Vec<ProgressEvent> {
            let Self { events, waiting, heard } = self;
            drop(events);

            db_block_on(tell_in_order(waiting));

            heard.lock().unwrap().clone()
        }
    }

    #[test]
    fn events_are_told_in_the_order_they_came() {
        let queue = Held::new();
        queue.push(ProgressEvent::Start);
        queue.push(ProgressEvent::Position);
        queue.push(ProgressEvent::Stop);

        let heard = queue.finish();

        assert_eq!(heard, [ProgressEvent::Start, ProgressEvent::Position, ProgressEvent::Stop]);
    }

    #[test]
    fn a_stop_finds_a_place_behind_too_many_positions() {
        let queue = Held::new();
        for _ in 0..MAX_WAITING {
            queue.push(ProgressEvent::Position);
        }

        queue.push(ProgressEvent::Stop);

        let heard = queue.finish();
        assert_eq!(heard.last(), Some(&ProgressEvent::Stop));
    }
}
