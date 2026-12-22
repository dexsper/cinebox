//! The plugins that run now. A task owns each of them from the start to the end, and a slot leads to that task.

use std::collections::HashMap;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use futures_util::future::{Either, select};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, oneshot, watch};

use super::life::Life;
use crate::manifest::PluginId;
use crate::runtime::{LostThreads, Permit, StopReason};

/// Each runtime may take up its whole memory limit, and a TV has little to spare.
const MAX_LIVING: usize = 4;
const MAX_LOOKS: usize = 1;

/// A thread that was given up keeps a core of the processor busy, and a TV has four of them.
const MAX_LOST_THREADS: usize = 3;

// Replaced whole, so a poisoned lock still holds a valid time.
type LastUse = Arc<Mutex<Instant>>;

#[derive(Clone)]
pub(super) enum Phase {
    Starting,

    Running(Arc<Life>),

    /// Lasts until the user turns the plugin off and on.
    Failed(StopReason),
}

struct Slot {
    phase: watch::Receiver<Phase>,

    // Dropping it tells the task to end the plugin. `None` once that has happened.
    stop: Option<oneshot::Sender<()>>,

    // Every call holds a copy, so the plugin is idle while this is the only one. Holds the time the last call ended.
    last_use: LastUse,
}

pub(super) struct Living {
    // Only whole slots are put in and taken out, so a poisoned lock still holds a valid map.
    slots: Mutex<HashMap<PluginId, Slot>>,

    // Closed together with the registry, under the lock of `slots`.
    places: Arc<Semaphore>,

    // Apart from the rest: an installation must not wait until busy plugins come to a pause.
    look_places: Arc<Semaphore>,

    lost_threads: LostThreads,

    /// Told whenever a plugin may have become free to give way.
    became_idle: Notify,
}

/// What a call finds when it comes to a plugin.
pub(super) enum Entry<'living> {
    /// The plugin runs, starts or has failed.
    Taken(Seat<'living>),

    /// Nobody runs the plugin yet. The occupant has to be given to a task that does.
    Vacant(Seat<'living>, Occupant),

    /// The plugin is coming to its end. A new one can start after that.
    Leaving(End),

    /// The registry is closed, and nothing starts any more.
    Closed,
}

/// A call's hold on a plugin, which does not give way to others until this is dropped.
pub(super) struct Seat<'living> {
    living: &'living Living,

    phase: watch::Receiver<Phase>,

    // `None` only while the seat is being dropped.
    last_use: Option<LastUse>,
}

/// The task's end of a slot. The slot goes away with it.
pub(super) struct Occupant {
    living: Arc<Living>,
    plugin: PluginId,
    phase: watch::Sender<Phase>,
    stop: oneshot::Receiver<()>,
}

/// The end of a plugin that was told to stop.
pub(super) struct End(watch::Receiver<Phase>);

impl Slot {
    /// `None` when the plugin has to stay: it is used, is starting, or has stopped and keeps the reason here.
    fn idle_since(&self) -> Option<Instant> {
        let is_running = match &*self.phase.borrow() {
            Phase::Running(life) => life.stop_reason().is_none(),
            Phase::Starting | Phase::Failed(_) => false,
        };

        let is_idle = is_running && self.stop.is_some() && Arc::strong_count(&self.last_use) == 1;

        is_idle.then(|| *self.last_use.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn dismiss(&mut self) -> End {
        self.stop = None;

        End(self.phase.clone())
    }
}

impl Default for Living {
    fn default() -> Self {
        Self {
            slots: Mutex::default(),
            places: Arc::new(Semaphore::new(MAX_LIVING)),
            look_places: Arc::new(Semaphore::new(MAX_LOOKS)),
            lost_threads: LostThreads::default(),
            became_idle: Notify::new(),
        }
    }
}

impl Living {
    fn slots(&self) -> MutexGuard<'_, HashMap<PluginId, Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether [`Self::dismiss_all`] was called.
    pub(super) fn is_closed(&self) -> bool {
        self.places.is_closed()
    }

    pub(super) fn enter(self: &Arc<Self>, plugin: &PluginId) -> Entry<'_> {
        let mut slots = self.slots();

        if self.is_closed() {
            return Entry::Closed;
        }

        if let Some(slot) = slots.get_mut(plugin) {
            if slot.stop.is_none() {
                return Entry::Leaving(End(slot.phase.clone()));
            }

            return Entry::Taken(self.seat(slot));
        }

        let (phase, shown_phase) = watch::channel(Phase::Starting);
        let (stop, told_to_stop) = oneshot::channel();
        let last_use = Arc::new(Mutex::new(Instant::now()));
        let slot = Slot { phase: shown_phase, stop: Some(stop), last_use };
        let seat = self.seat(&slot);
        slots.insert(plugin.clone(), slot);

        let occupant = Occupant { living: Arc::clone(self), plugin: plugin.clone(), phase, stop: told_to_stop };

        Entry::Vacant(seat, occupant)
    }

    fn seat(&self, slot: &Slot) -> Seat<'_> {
        Seat { living: self, phase: slot.phase.clone(), last_use: Some(Arc::clone(&slot.last_use)) }
    }

    pub(super) fn life(&self, plugin: &PluginId) -> Option<Arc<Life>> {
        match &*self.slots().get(plugin)?.phase.borrow() {
            Phase::Running(life) => Some(Arc::clone(life)),
            Phase::Starting | Phase::Failed(_) => None,
        }
    }

    /// Why the plugin does not run although it is turned on. `None` when it does, or will at the next call.
    pub(super) fn stop_reason(&self, plugin: &PluginId) -> Option<StopReason> {
        let reason = match &*self.slots().get(plugin)?.phase.borrow() {
            Phase::Running(life) => life.stop_reason(),
            Phase::Failed(reason) => Some(reason.clone()),
            Phase::Starting => None,
        };

        // Closed by the app itself, to be started again.
        reason.filter(|reason| *reason != StopReason::Closed)
    }

    pub(super) fn plugins(&self) -> Vec<PluginId> {
        self.slots().keys().cloned().collect()
    }

    /// Stop `plugin`, also in the middle of its start, and wait for its end. The next call starts it anew.
    pub(super) async fn close(&self, plugin: &PluginId) {
        let end = self.slots().get_mut(plugin).map(Slot::dismiss);

        if let Some(end) = end {
            end.wait().await;
        }
    }

    /// Tell every plugin to stop, and let nobody start one after that.
    pub(super) fn dismiss_all(&self) -> Vec<End> {
        let mut slots = self.slots();
        self.places.close();

        slots.values_mut().map(Slot::dismiss).collect()
    }

    /// The right to run one more plugin. When too many run, the one that was idle the longest gives way.
    ///
    /// # Errors
    ///
    /// [`StopReason::Closed`] once the registry is closed, [`StopReason::NoRoom`] when too many threads were given up.
    pub(super) async fn permit(&self) -> Result<Permit, StopReason> {
        // Asked before too, so that nobody gives way for nothing.
        self.check_room()?;
        let place = self.place().await.ok_or(StopReason::Closed)?;
        self.check_room()?;

        Ok(Permit::new(place, self.lost_threads.clone()))
    }

    fn check_room(&self) -> Result<(), StopReason> {
        if self.lost_threads.count() < MAX_LOST_THREADS { Ok(()) } else { Err(StopReason::NoRoom) }
    }

    /// `None` once the registry is closed.
    async fn place(&self) -> Option<OwnedSemaphorePermit> {
        let mut waiting = pin!(Arc::clone(&self.places).acquire_owned());

        loop {
            // Listens from here on, so a plugin that becomes idle during the search is not missed.
            let became_idle = self.became_idle.notified();

            if let Ok(place) = Arc::clone(&self.places).try_acquire_owned() {
                return Some(place);
            }

            if let Some(end) = self.dismiss_idlest() {
                end.wait().await;
            }

            if let Either::Left((place, _)) = select(waiting.as_mut(), pin!(became_idle)).await {
                return place.ok();
            }
        }
    }

    /// The right to run code once for a look at it.
    ///
    /// # Errors
    ///
    /// [`StopReason::NoRoom`] when too many threads were given up.
    pub(super) async fn look_permit(&self) -> Result<Permit, StopReason> {
        // An error means that the semaphore is closed, and nothing closes this one.
        let place = Arc::clone(&self.look_places).acquire_owned().await.map_err(|_| StopReason::Closed)?;
        self.check_room()?;

        Ok(Permit::new(place, self.lost_threads.clone()))
    }

    fn dismiss_idlest(&self) -> Option<End> {
        let mut slots = self.slots();
        let idle = slots.values_mut().filter_map(|slot| Some((slot.idle_since()?, slot)));
        let (_, slot) = idle.min_by_key(|(since, _)| *since)?;

        Some(slot.dismiss())
    }
}

impl Seat<'_> {
    /// Waits for the end of the start. `None` when the plugin was stopped before it.
    pub(super) async fn life(&mut self) -> Option<Result<Arc<Life>, StopReason>> {
        // An error means that the task is gone, and the slot with it.
        let phase = self.phase.wait_for(|phase| !matches!(phase, Phase::Starting)).await.ok()?.clone();

        match phase {
            Phase::Running(life) => Some(Ok(life)),
            Phase::Failed(reason) => Some(Err(reason)),
            Phase::Starting => None,
        }
    }
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        // The copy goes before the news, or whoever hears them would still find the plugin in use.
        if let Some(last_use) = self.last_use.take() {
            *last_use.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        }

        self.living.became_idle.notify_waiters();
    }
}

impl Occupant {
    pub(super) fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    /// Does `work` unless the plugin has to end first. `work` is dropped then, and `None` comes back at most once.
    pub(super) async fn unless_stopped<T>(&mut self, work: impl Future<Output = T>) -> Option<T> {
        match select(pin!(work), &mut self.stop).await {
            Either::Left((outcome, _)) => Some(outcome),
            Either::Right(_) => None,
        }
    }

    /// Lets the calls that wait go on.
    pub(super) fn show(&self, phase: Phase) {
        self.phase.send_replace(phase);

        // All of them may have given up in the meantime.
        self.living.became_idle.notify_waiters();
    }

    /// Waits until the plugin has to end. Must not follow a `None` of [`Self::unless_stopped`].
    pub(super) async fn told_to_stop(&mut self) {
        // The sender is only ever dropped, never used, so an error is the news itself.
        drop((&mut self.stop).await);
    }
}

impl Drop for Occupant {
    fn drop(&mut self) {
        // `phase` closes after this, so whoever waits for the end finds the slot gone.
        self.living.slots().remove(&self.plugin);
    }
}

impl End {
    pub(super) async fn wait(mut self) {
        while self.0.changed().await.is_ok() {}
    }
}
