//! What the app gives to a running plugin: network, storage, logs, and tools JavaScript lacks.

mod binary;
mod bindings;
mod crypto;
mod encoding;
mod html;
mod urls;
pub(crate) mod web;
mod xml;

use std::fmt;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use futures_util::future::{Either, select};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tracing::Level;
use zeroize::Zeroizing;

use crate::manifest::PluginId;
use crate::store::Store;
use web::Web;

pub(crate) use binary::to_hex;
pub(crate) use bindings::{NativeModule, install};

const MAX_LOG_BYTES: usize = 4 * 1_024;
const MIN_SECRET_BYTES: usize = 4;

/// The outside world of one plugin.
pub(crate) struct Host {
    plugin: PluginId,

    // `None` while the plugin only describes itself, and once it is closed: a thread that cannot be ended must not keep
    // the database open. Replaced whole, so a poisoned lock still holds a valid value.
    services: Mutex<Option<Services>>,

    // Replaced whole, so a poisoned lock still holds a valid list.
    secrets: RwLock<Vec<Zeroizing<String>>>,

    // Work with the storage holds it for reading, so whoever closes the host waits for that work.
    is_closed: tokio::sync::RwLock<bool>,

    // Requests are not waited for: they end at this news.
    is_closing: watch::Sender<bool>,
}

#[derive(Debug, Clone)]
pub(crate) struct Services {
    /// The app's own runtime. Requests run there, so a plugin that hangs does not hold up its connections.
    pub(crate) runtime: Handle,

    pub(crate) web: Arc<Web>,

    pub(crate) store: Store,
}

impl Host {
    pub(crate) fn new(plugin: PluginId, services: Option<Services>) -> Self {
        Self {
            plugin,
            services: Mutex::new(services),
            secrets: RwLock::default(),
            is_closed: tokio::sync::RwLock::default(),
            is_closing: watch::Sender::default(),
        }
    }

    fn services(&self) -> Option<Services> {
        self.services.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Values to cut out of the logs from now on.
    pub(crate) fn set_secrets(&self, secrets: Vec<Zeroizing<String>>) {
        *self.secrets.write().unwrap_or_else(PoisonError::into_inner) = secrets;
    }

    /// `None`, and nothing done, once the host is closed. Closing it waits for `work`.
    pub(crate) async fn while_open<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let is_closed = self.is_closed.read().await;

        if *is_closed {
            return None;
        }

        Some(work.await)
    }

    /// `None` once the host is closed, also in the middle of `work`, which is dropped then.
    pub(crate) async fn until_closed<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let mut is_closing = self.is_closing.subscribe();

        match select(pin!(is_closing.wait_for(|is_closing| *is_closing)), pin!(work)).await {
            Either::Left(_) => None,
            Either::Right((outcome, _)) => Some(outcome),
        }
    }

    /// After this the plugin changes nothing in its storage and sends nothing, even if its thread still runs.
    pub(crate) async fn close(&self) {
        self.is_closing.send_replace(true);
        *self.is_closed.write().await = true;
        *self.services.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    pub(crate) fn log(&self, level: Level, text: &str) {
        let plugin = self.plugin.as_str();
        let text = self.redacted(text);

        match level {
            Level::ERROR => tracing::error!(plugin, "{text}"),
            Level::WARN => tracing::warn!(plugin, "{text}"),
            Level::DEBUG => tracing::debug!(plugin, "{text}"),
            _ => tracing::info!(plugin, "{text}"),
        }
    }

    /// `text` without the secrets of the settings, cut to a length fit for a log.
    pub(crate) fn redacted(&self, text: &str) -> String {
        let secrets = self.secrets.read().unwrap_or_else(PoisonError::into_inner);

        // Shorter values are too likely to be a part of an ordinary word.
        let long_enough = secrets.iter().filter(|secret| secret.len() >= MIN_SECRET_BYTES);
        let mut shown = long_enough.fold(text.to_owned(), |text, secret| text.replace(secret.as_str(), "***"));

        shown.truncate(shown.floor_char_boundary(MAX_LOG_BYTES));

        shown
    }
}

impl fmt::Debug for Host {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Host").field("plugin", &self.plugin).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::future::{pending, ready};
    use std::time::Duration;

    use tokio::sync::oneshot;
    use tokio::time::timeout;

    use super::*;

    const MOMENT: Duration = Duration::from_millis(50);

    fn host() -> Host {
        Host::new(PluginId::parse("a.a").unwrap(), None)
    }

    #[test]
    fn secrets_are_cut_out_of_the_logs() {
        let host = host();
        host.set_secrets(vec!["hunter2".to_owned().into(), "a".to_owned().into()]);

        assert_eq!(host.redacted("https://a.com/?token=hunter2&a=1"), "https://a.com/?token=***&a=1");
    }

    #[test]
    fn long_texts_are_cut() {
        assert_eq!(host().redacted(&"т".repeat(MAX_LOG_BYTES)).len(), MAX_LOG_BYTES);
    }

    #[tokio::test]
    async fn closing_waits_for_the_storage() {
        let host = host();
        let (finish, finished) = oneshot::channel();
        let mut work = pin!(host.while_open(finished));
        let mut closing = pin!(host.close());

        assert!(timeout(MOMENT, &mut work).await.is_err());
        assert!(timeout(MOMENT, &mut closing).await.is_err(), "the work has not ended");

        finish.send(1).unwrap();

        assert_eq!(work.await, Some(Ok(1)));

        closing.await;

        assert_eq!(host.while_open(ready(1)).await, None);
    }

    #[tokio::test]
    async fn closing_ends_the_requests() {
        let host = host();
        let mut request = pin!(host.until_closed(pending::<()>()));

        assert!(timeout(MOMENT, &mut request).await.is_err());

        host.close().await;

        assert_eq!(request.await, None);
        assert_eq!(host.until_closed(ready(1)).await, None);
    }
}
