//! An installed plugin as the app shows it.

use std::sync::Arc;

use super::origin::Origin;
use super::records::{Record, RefusedUpdate, Update};
use super::settings::SettingValue;
use super::source::InstallSource;
use crate::manifest::{HostPattern, Manifest};
use crate::runtime::{CallError, StopReason};

/// A plugin as it was when [`super::Registry`] was asked. Cheap to make and to copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub(super) record: Arc<Record>,
    pub(super) stop_reason: Option<StopReason>,
    pub(super) last_error: Option<CallError>,

    /// How often since the app started the plugin may have changed what it answers though its record says the same: see
    /// [`super::actions`].
    pub(super) action_count: u64,
}

impl Installed {
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.record.current.manifest
    }

    /// Of what the plugin gives now.
    #[must_use]
    pub fn origin(&self) -> Origin {
        self.record.origin
    }

    #[must_use]
    pub fn source(&self) -> &InstallSource {
        &self.record.source
    }

    /// The sites the user agreed to, and the only ones the plugin reaches.
    #[must_use]
    pub fn hosts(&self) -> &[HostPattern] {
        &self.record.current.hosts
    }

    #[must_use]
    pub fn is_on(&self) -> bool {
        self.record.is_on
    }

    /// `None` when the user has not filled the setting in.
    #[must_use]
    pub fn setting(&self, key: &str) -> Option<&SettingValue> {
        self.record.current.settings.get(key)
    }

    /// Whether nothing has changed since `before` that the answers of the plugin depend on: neither its code, its sites
    /// or its settings, nor by an action among them, which may have logged the user in, nor by installing the same code
    /// again. An answer from then can be kept.
    #[must_use]
    pub fn answers_as(&self, before: &Self) -> bool {
        if self.action_count != before.action_count || self.record.origin != before.record.origin {
            return false;
        }

        Arc::ptr_eq(&self.record, &before.record) || self.record.current == before.record.current
    }

    /// Whether the plugin may be given what a card from `origin` has for a player. An update changes nothing in that:
    /// new code has to understand what the old one gave, as it does with what is in its storage.
    #[must_use]
    pub fn can_play(&self, origin: Origin) -> bool {
        self.record.origin == origin
    }

    /// Why the plugin was turned off by itself, or gives no more answers until it is turned off and on.
    #[must_use]
    pub fn stop_reason(&self) -> Option<&StopReason> {
        self.stop_reason.as_ref()
    }

    /// The last call that failed since the app started or the plugin was turned off.
    #[must_use]
    pub fn last_error(&self) -> Option<&CallError> {
        self.last_error.as_ref()
    }

    /// The version that is downloaded and waits to be applied or agreed to.
    #[must_use]
    pub fn update(&self) -> Option<&Update> {
        self.record.update.as_ref()
    }

    /// Hosts of the waiting update that the user has not agreed to.
    #[must_use]
    pub fn new_hosts(&self) -> Vec<HostPattern> {
        let update = self.update().filter(|update| !update.is_ready());

        update.map(|update| self.record.current.new_hosts(&update.manifest.hosts)).unwrap_or_default()
    }

    /// The last version that could not start.
    #[must_use]
    pub fn refused_update(&self) -> Option<&RefusedUpdate> {
        self.record.refused.as_ref()
    }
}
