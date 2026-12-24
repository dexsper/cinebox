//! Starts a plugin when somebody calls it, and returns to the version before when a new one does not start.

use std::error::Error;
use std::sync::Arc;

use serde::Deserialize;

use super::code::{CodeHash, StoredCode};
use super::life::{Life, World};
use super::living::{Entry, Occupant, Phase, Seat};
use super::records::{AfterStart, Record, Release};
use super::{Answer, Inner};
use crate::bundle::Bundle;
use crate::host::web::Web;
use crate::host::{Host, Services};
use crate::manifest::{HostPattern, PluginId};
use crate::runtime::{Call, CallError, Runner, Start, StopReason};

/// The part of a manifest that must not differ from what the user agreed to.
#[derive(Deserialize)]
struct Identity {
    id: PluginId,

    #[serde(default)]
    hosts: Vec<HostPattern>,
}

impl Release {
    /// Whether the code that runs has the id of the installed plugin, and no hosts beyond the agreed ones.
    fn is_described_by(&self, description: &str) -> bool {
        let Ok(identity) = serde_json::from_str::<Identity>(description) else { return false };

        identity.id == self.manifest.id && self.new_hosts(&identity.hosts).is_empty()
    }
}

impl Inner {
    pub(super) async fn call(self: &Arc<Self>, plugin: &PluginId, call: &Call) -> Result<Answer, CallError> {
        let (_seat, life) = self.enter(plugin).await?;
        let value = life.call(call).await?;

        Ok(Answer { value, edition: life.edition().clone() })
    }

    async fn enter(self: &Arc<Self>, plugin: &PluginId) -> Result<(Seat<'_>, Arc<Life>), CallError> {
        loop {
            if self.record_on(plugin).is_none() {
                return Err(CallError::Unavailable);
            }

            let mut seat = match self.living.enter(plugin) {
                Entry::Taken(seat) => seat,
                Entry::Vacant(seat, occupant) => {
                    // The slot stands for the task: `Living::close` ends it and waits for that. The task must not
                    // depend on this call, which may be given up before the plugin has started.
                    drop(self.runtime.spawn(Arc::clone(self).occupy(occupant)));

                    seat
                }
                Entry::Leaving(end) => {
                    end.wait().await;
                    continue;
                }
                Entry::Closed => return Err(CallError::Stopped(StopReason::Closed)),
            };

            let Some(started) = seat.life().await else { continue };
            let life = started.map_err(CallError::Stopped)?;

            // The records are updated a moment before the old version is told to stop.
            if self.ledger.get(plugin).is_some_and(|record| record.edition() != *life.edition()) {
                drop(seat);
                self.living.close(plugin).await;
                continue;
            }

            return Ok((seat, life));
        }
    }

    fn record_on(&self, plugin: &PluginId) -> Option<Arc<Record>> {
        self.ledger.get(plugin).filter(|record| record.is_on)
    }

    async fn occupy(self: Arc<Self>, mut occupant: Occupant) {
        match self.start(&mut occupant).await {
            Ok(life) => {
                let life = Arc::new(life);
                occupant.show(Phase::Running(Arc::clone(&life)));

                // Whoever changed a setting during the start found nobody to tell.
                self.reconfigure(occupant.plugin());

                let ended = occupant.unless_stopped(life.ended()).await;
                life.end().await;

                // The slot keeps the reason until the user turns the plugin off and on.
                if ended.is_some() {
                    occupant.told_to_stop().await;
                }
            }
            // Told to stop already, or turned off before the start.
            Err(StopReason::Closed) => {}
            Err(reason) => {
                occupant.show(Phase::Failed(reason));
                occupant.told_to_stop().await;
            }
        }

        self.ledger.catch_up().await;
    }

    async fn start(&self, occupant: &mut Occupant) -> Result<Life, StopReason> {
        loop {
            // Read only now that the slot is taken. A change made earlier is seen here, a later one closes the slot.
            let record = self.record_on(occupant.plugin()).ok_or(StopReason::Closed)?;

            let started = self.start_current(&record, occupant).await;
            let hash = &record.current.hash;

            match self.note_end_of_start(occupant.plugin(), hash, started.as_ref().err()).await {
                AfterStart::Stays => return started,
                // There is only one version to go back to, so this ends.
                AfterStart::WentBack => {}
            }
        }
    }

    async fn start_current(&self, record: &Record, occupant: &mut Occupant) -> Result<Life, StopReason> {
        let release = &record.current;
        let world = self.world_of(release);
        let started = occupant.unless_stopped(self.launch(release, &world)).await;

        match started.unwrap_or(Err(StopReason::Closed)) {
            Ok(runner) => Ok(Life::new(record.edition(), runner, world)),
            Err(reason) => {
                // The code may have run, and its thread may go on for a moment. It must not change the storage now.
                world.host.close().await;

                Err(reason)
            }
        }
    }

    fn world_of(&self, release: &Release) -> World {
        let told = release.configuration(self.language());
        let web = Arc::new(Web::new(Arc::clone(&self.net), told.access.clone()));
        let services = Services { runtime: self.runtime.clone(), web: Arc::clone(&web), store: self.store.clone() };
        let host = Host::new(release.manifest.id.clone(), Some(services));
        host.set_secrets(told.secrets.clone());

        World { host: Arc::new(host), web, told }
    }

    async fn launch(&self, release: &Release, world: &World) -> Result<Runner, StopReason> {
        let permit = self.living.permit().await?;
        let plugin = &release.manifest.id;
        self.mark_start(plugin, &release.hash).await;

        let start = Start {
            bundle: self.load(plugin, &release.hash).await?,
            host: Arc::clone(&world.host),
            config: world.told.json.clone(),
            limits: self.limits,
        };

        let (runner, description) = Runner::start(start, permit).await?;

        if !release.is_described_by(&description) {
            return Err(StopReason::Changed);
        }

        Ok(runner)
    }

    /// Notes that `hash` is about to run. If the whole app goes down with it, the note is there at the next start.
    pub(super) async fn mark_start(&self, plugin: &PluginId, hash: &CodeHash) {
        let marked = self.ledger.change_record(plugin, |record| {
            // After `forget_starts` the app may exit at any moment, and nobody would take the mark away.
            if !self.living.is_closed() {
                record.starting.insert(hash.clone());
            }

            Ok(())
        });

        // The mark only guards against a crash, and a full disk must not turn every plugin off.
        if let Err(error) = marked.await {
            let error: &dyn Error = &error;
            tracing::warn!(%plugin, error, "a plugin starts without a mark");
        }
    }

    /// Turns the marks that a crash left into what they mean, and removes the code nobody needs after that.
    pub(super) async fn recover(&self) {
        if self.ledger.snapshot().values().any(|record| !record.starting.is_empty()) {
            let settled = self.ledger.note(|records| {
                for record in records.values_mut() {
                    Arc::make_mut(record).settle();
                }
            });

            settled.await;
        }

        let folder = self.code.read().await;
        self.clean(&folder).await;
    }

    /// Takes every mark away. A look at an update does not end with the registry, and its mark must not stay behind.
    pub(super) async fn forget_starts(&self) {
        if self.ledger.latest().await.values().all(|record| record.starting.is_empty()) {
            return;
        }

        let forgotten = self.ledger.note(|records| {
            for record in records.values_mut() {
                Arc::make_mut(record).starting.clear();
            }
        });

        forgotten.await;
    }

    async fn note_end_of_start(&self, plugin: &PluginId, hash: &CodeHash, failure: Option<&StopReason>) -> AfterStart {
        let after_start = self.ledger.note_record(plugin, |record| record.end_start(hash, failure)).await;

        // Whoever holds the folder may be waiting for this very start to end, and cleans up after that.
        if let Ok(code) = self.code.try_write() {
            self.clean(&code).await;
        }

        // The plugin may have been removed in the meantime.
        after_start.unwrap_or(AfterStart::Stays)
    }

    async fn load(&self, plugin: &PluginId, hash: &CodeHash) -> Result<Arc<Bundle>, StopReason> {
        let code = self.code.read().await;

        let stored = code.read(plugin, hash).await.map_err(|error| {
            tracing::warn!(%plugin, %error, "cannot read the code of a plugin");

            StopReason::Damaged
        })?;

        let outdated = match stored {
            StoredCode::Ready(bundle) => return Ok(Arc::new(bundle)),
            StoredCode::Outdated(bundle) => bundle,
        };

        let refreshed = outdated.refreshed().await.map_err(|error| StopReason::CannotCompile(error.to_string()))?;
        let refreshed = Arc::new(refreshed);

        if let Err(error) = code.write(plugin, hash, Arc::clone(&refreshed)).await {
            tracing::warn!(%plugin, %error, "cannot store the code of a plugin, it is compiled at every start");
        }

        Ok(refreshed)
    }

    /// Tells a plugin that runs about its settings, its hosts and the language as they are now.
    pub(super) fn reconfigure(&self, plugin: &PluginId) {
        let Some(life) = self.living.life(plugin) else { return };

        life.configure(|| Some(self.ledger.get(plugin)?.current.configuration(self.language())));
    }
}
