//! Which picture of a plugin is downloaded next: those on the screen go before those that were scrolled past.
//!
//! Pictures of TMDB have no turns and all come at once. A large screen shows more of them than any limit lets through,
//! and a few that hang would keep the others waiting.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cinebox_plugins::{MAX_PARALLEL_IMAGES, PluginId};
use tokio::sync::oneshot;

/// Shared by the thread that draws, which knows what is on the screen, and by the downloads. The sites of a plugin that
/// do not answer hold up only its own pictures.
#[derive(Debug, Clone, Default)]
pub(super) struct Turns {
    state: Arc<Mutex<State>>,
}

#[derive(Debug, Default)]
struct State {
    /// How many pictures of each plugin are downloaded now, at most [`MAX_PARALLEL_IMAGES`]: the registry of plugins
    /// would let one more wait, and there the first come is the first served.
    busy: HashMap<PluginId, usize>,

    /// By the keys of their pictures. There are none of a plugin that has room.
    waiting: HashMap<String, Waiting>,

    /// How many tickets were given out.
    tickets: u64,
}

#[derive(Debug)]
struct Waiting {
    plugin: PluginId,

    urgency: Urgency,

    call: oneshot::Sender<Turn>,
}

/// The greatest goes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Urgency {
    /// The last frame that had the picture on the screen.
    seen_in: u64,

    /// The number of its ticket. A screen is drawn from top to bottom.
    number: Reverse<u64>,
}

/// For one picture that was asked for.
#[derive(Debug)]
pub(super) struct Ticket {
    turns: Turns,

    plugin: PluginId,

    key: String,

    urgency: Urgency,
}

/// Lets one picture be downloaded. The next one may follow once this is dropped.
#[derive(Debug)]
pub(super) struct Turn {
    turns: Turns,

    plugin: PluginId,
}

impl Turns {
    /// For the picture `key` of `plugin`, which was asked for in the frame `seen_in`.
    #[must_use]
    pub(super) fn ticket(&self, plugin: &PluginId, key: &str, seen_in: u64) -> Ticket {
        let mut state = self.lock();
        state.tickets += 1;
        let urgency = Urgency { seen_in, number: Reverse(state.tickets) };

        Ticket { turns: self.clone(), plugin: plugin.clone(), key: key.to_owned(), urgency }
    }

    /// The picture `key` is on the screen in the frame `seen_in` too.
    pub(super) fn note_seen(&self, key: &str, seen_in: u64) {
        if let Some(waiting) = self.lock().waiting.get_mut(key) {
            waiting.urgency.seen_in = seen_in;
        }
    }

    /// Nobody wants the pictures any more that wait for their turn.
    pub(super) fn forget_waiting(&self) {
        self.lock().waiting.clear();
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // No change of the state can stop halfway, so it is right also after a panic.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn take_most_urgent(&mut self, plugin: &PluginId) -> Option<Waiting> {
        let of_plugin = self.waiting.iter().filter(|(_, waiting)| waiting.plugin == *plugin);
        let (key, _) = of_plugin.max_by_key(|(_, waiting)| waiting.urgency)?;
        let key = key.clone();

        self.waiting.remove(&key)
    }
}

impl Ticket {
    /// Ends when the picture may be downloaded, with `None` when nobody wants it any more.
    pub(super) async fn turn(self) -> Option<Turn> {
        let Self { turns, plugin, key, urgency } = self;
        let (call, called) = oneshot::channel();

        {
            let mut state = turns.lock();
            let busy = state.busy.entry(plugin.clone()).or_default();

            if *busy < MAX_PARALLEL_IMAGES {
                *busy += 1;
                drop(state);

                return Some(Turn { turns, plugin });
            }

            state.waiting.insert(key, Waiting { plugin, urgency, call });
        }

        called.await.ok()
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut state = self.turns.lock();

        let Some(next) = state.take_most_urgent(&self.plugin) else {
            if let Some(busy) = state.busy.get_mut(&self.plugin) {
                *busy -= 1;
            }

            return;
        };

        // Whoever has stopped waiting drops the turn that comes back, and that calls the one after.
        drop(state);
        drop(next.call.send(Self { turns: self.turns.clone(), plugin: next.plugin }));
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt as _;

    use super::*;

    fn plugin() -> PluginId {
        PluginId::parse("test.films").unwrap()
    }

    /// The turn of the picture `key` if it need not wait, or the future that ends with it.
    fn ask(
        turns: &Turns,
        plugin: &PluginId,
        key: &str,
        seen_in: u64,
    ) -> impl Future<Output = Option<Turn>> + Unpin + use<> {
        Box::pin(turns.ticket(plugin, key, seen_in).turn())
    }

    /// Takes all places that the plugin has.
    fn fill(turns: &Turns) -> Vec<Turn> {
        let places = 0..MAX_PARALLEL_IMAGES;
        let turn_of = |place: usize| ask(turns, &plugin(), &format!("busy {place}"), 0).now_or_never();

        places.map(|place| turn_of(place).flatten().unwrap()).collect()
    }

    #[test]
    fn a_picture_on_the_screen_goes_before_those_scrolled_past() {
        let turns = Turns::default();
        let mut busy = fill(&turns);
        let asked = ["past", "first", "second"].map(|key| (key, ask(&turns, &plugin(), key, 1)));
        let mut waiting = Vec::from(asked);
        assert!(waiting.iter_mut().all(|(_, turn)| turn.now_or_never().is_none()));

        turns.note_seen("second", 2);
        turns.note_seen("first", 2);

        let mut order = Vec::new();
        while !waiting.is_empty() {
            busy.pop();
            let mut called = waiting.iter_mut().enumerate();
            let next = called.find_map(|(index, (_, turn))| Some((index, turn.now_or_never()??)));
            let (index, turn) = next.unwrap();
            busy.push(turn);
            order.push(waiting.remove(index).0);
        }

        assert_eq!(order, ["first", "second", "past"]);
    }

    #[test]
    fn a_plugin_that_is_slow_does_not_hold_up_the_others() {
        let turns = Turns::default();
        let _busy = fill(&turns);

        let of_another = ask(&turns, &PluginId::parse("test.music").unwrap(), "poster", 0).now_or_never();

        assert!(of_another.flatten().is_some());
    }

    #[test]
    fn whoever_stops_waiting_leaves_its_turn_to_the_next() {
        let turns = Turns::default();
        let mut busy = fill(&turns);
        let mut gone = ask(&turns, &plugin(), "gone", 2);
        let mut next = ask(&turns, &plugin(), "next", 1);
        assert!((&mut gone).now_or_never().is_none());
        assert!((&mut next).now_or_never().is_none());

        drop(gone);
        busy.pop();

        assert!(next.now_or_never().flatten().is_some());
    }

    #[test]
    fn a_place_is_free_again_after_its_download() {
        let turns = Turns::default();

        for _ in 0..3 {
            assert_eq!(fill(&turns).len(), MAX_PARALLEL_IMAGES);
        }
    }

    #[test]
    fn what_nobody_wants_any_more_is_not_downloaded() {
        let turns = Turns::default();
        let _busy = fill(&turns);
        let mut waiting = ask(&turns, &plugin(), "waiting", 1);
        assert!((&mut waiting).now_or_never().is_none());

        turns.forget_waiting();

        assert!(matches!(waiting.now_or_never(), Some(None)));
    }
}
