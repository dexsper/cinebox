//! An installed plugin as the app shows it.

use std::sync::Arc;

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
}

impl Installed {
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.record.current.manifest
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
