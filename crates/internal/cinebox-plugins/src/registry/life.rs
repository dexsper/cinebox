//! A plugin that runs, with everything that was made for it alone.

use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use super::origin::Edition;
use super::settings::Configuration;
use crate::host::Host;
use crate::host::web::Web;
use crate::runtime::{Call, CallError, Runner, StopReason};

pub(super) struct Life {
    edition: Edition,

    runner: Runner,

    host: Arc<Host>,

    web: Arc<Web>,

    // What the plugin was told last. Replaced whole, so a poisoned lock still holds a valid value.
    told: Mutex<Configuration>,
}

/// The outside world of a plugin, made before the plugin itself.
pub(super) struct World {
    pub(super) host: Arc<Host>,
    pub(super) web: Arc<Web>,
    pub(super) told: Configuration,
}

impl Life {
    pub(super) fn new(edition: Edition, runner: Runner, world: World) -> Self {
        let World { host, web, told } = world;

        Self { edition, runner, host, web, told: Mutex::new(told) }
    }

    /// Of what the plugin answers. Another version may have taken its place in the records already.
    pub(super) fn edition(&self) -> &Edition {
        &self.edition
    }

    pub(super) async fn call(&self, call: &Call) -> Result<Value, CallError> {
        self.runner.call(call).await
    }

    /// `None` while the plugin runs.
    pub(super) fn stop_reason(&self) -> Option<StopReason> {
        self.runner.stop_reason()
    }

    /// Passes on what `read` gives. `read` runs under the lock, so of two changes at once the later one stays.
    pub(super) fn configure(&self, read: impl FnOnce() -> Option<Configuration>) {
        let mut told = self.told.lock().unwrap_or_else(PoisonError::into_inner);

        let Some(next) = read().filter(|next| *next != *told) else { return };

        // The plugin must not get a secret before the logs know that they have to hide it.
        self.host.set_secrets(next.secrets.clone());
        self.web.set_access(next.access.clone());
        self.runner.configure(next.json.clone());

        *told = next;
    }

    /// Waits until the plugin ends by itself. Somebody has to, or a hang goes unnoticed: see [`Runner::ended`].
    pub(super) async fn ended(&self) {
        self.runner.ended().await;
    }

    /// Stops the plugin. After this nothing of it reaches the network or its storage. Its thread is gone too, unless it
    /// hangs in a place where nothing can end it.
    pub(super) async fn end(&self) {
        self.runner.end().await;
        self.host.close().await;
    }
}
