//! Shared services owned by the thin app dispatcher. Screens borrow this.

pub(crate) mod discovery;
pub(crate) mod images;
pub(crate) mod jobs;
pub(crate) mod library;
pub(crate) mod plugins;
pub(crate) mod settings_input;
pub(crate) mod toasts;
pub(crate) mod youtube;

use std::collections::HashSet;
use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;

use cinebox_core::{
    LibraryMark, ListStatus, MediaKind, Settings, SettingsStore, Store, StoreError, TmdbId, allowed_image_sizes,
};
use cinebox_player::{Features, Player};
use cinebox_tmdb::ProxyInfo;
use egui_async::Bind;
use rust_i18n::t;
use tracing::{error, info, warn};

use crate::platform::FilePick;
use crate::screens::play::WatchCard;
use crate::services::images::ImageCache;
use crate::services::library::Library;
use crate::services::plugins::Plugins;
use crate::services::settings_input::adopt_proxy_info;
use crate::services::toasts::Toasts;
use crate::widgets::poster::{Posters, TileMarks};

pub(crate) struct Services {
    pub settings: Settings,
    pub store: Option<SettingsStore>,
    pub db: Option<Arc<Store>>,
    pub load_error: Option<String>,
    pub save_error: Option<String>,
    pub images: ImageCache,
    pub toasts: Toasts,
    pub player: Option<Arc<dyn Player>>,
    pub library: Library,
    /// One for the app, so that the TV player it loads serves every trailer.
    pub youtube: Arc<cinebox_youtube::Resolver>,
    pub plugins: Plugins,
    /// How the file dialog ended, until the page that opened it takes this.
    pub picked_file: Option<FilePick>,
    watched: HashSet<(MediaKind, TmdbId)>,
    home_needs_refresh: bool,
    keyless_refusal: jobs::KeylessRefusal,
    proxy_answer: Bind<Option<ProxyInfo>, Infallible>,
    found_proxy: Option<ProxyInfo>,
    torr_sync: Bind<jobs::SyncOutcome, jobs::JobError>,
    torr_sync_at: Option<f64>,
}

impl Services {
    pub(crate) fn boot(player: Option<Arc<dyn Player>>) -> Self {
        let (store, mut settings, load_error) = open_settings_store();
        let upgraded = mark_existing_setup_onboarded(&mut settings);
        let db = open_app_db(&settings);
        let images = ImageCache::with_db(db.clone());
        let plugins = Plugins::system(&settings);
        let watched_keys = db.as_ref().and_then(|db| db_block_on(db.watched_keys()).ok());
        let watched = watched_keys.unwrap_or_default().into_iter().collect();

        let library = db
            .as_ref()
            .and_then(|db| db_block_on(db.library_entries()).ok())
            .map(Library::from_entries)
            .unwrap_or_default();

        let mut services = Self {
            settings,
            store,
            db,
            load_error,
            save_error: None,
            images,
            toasts: Toasts::default(),
            player,
            library,
            youtube: youtube::resolver(),
            plugins,
            picked_file: None,
            watched,
            home_needs_refresh: false,
            keyless_refusal: jobs::KeylessRefusal::default(),
            proxy_answer: Bind::new(true),
            found_proxy: None,
            torr_sync: Bind::new(true),
            torr_sync_at: None,
        };

        if upgraded {
            services.persist();
        }

        services
    }

    #[cfg(test)]
    pub(crate) fn test_with_db(db: Arc<Store>) -> Self {
        Self {
            settings: Settings::default(),
            store: None,
            db: Some(db.clone()),
            load_error: None,
            save_error: None,
            images: ImageCache::with_db(Some(db)),
            toasts: Toasts::default(),
            player: None,
            library: Library::default(),
            youtube: Arc::new(cinebox_youtube::Resolver::new("http://127.0.0.1:9", None)),
            plugins: Plugins::new(None),
            picked_file: None,
            watched: HashSet::new(),
            home_needs_refresh: false,
            keyless_refusal: jobs::KeylessRefusal::default(),
            proxy_answer: Bind::new(true),
            found_proxy: None,
            torr_sync: Bind::new(true),
            torr_sync_at: None,
        }
    }

    /// Set up past the wizard, with nothing leaving the machine: a key that passes the format check, and TMDB
    /// and its images behind an address nothing answers, so whatever is not on `db` fails at once.
    #[cfg(test)]
    pub(crate) fn offline(db: Arc<Store>) -> Self {
        let mut services = Self::test_with_db(db);
        services.settings.general.onboarded = true;
        services.settings.tmdb.api_key = cinebox_core::SecretString::from("0123456789abcdef0123456789abcdef");
        services.settings.tmdb.proxy_url = String::from("http://127.0.0.1:9");

        services
    }

    /// What the player lets the user change; everything while there is none,
    /// since the settings still apply to the next run.
    #[must_use]
    pub(crate) fn player_features(&self) -> Features {
        self.player.as_ref().map_or(Features::ALL, |player| player.features())
    }

    #[must_use]
    pub(crate) fn is_watched(&self, kind: MediaKind, id: TmdbId) -> bool {
        self.watched.contains(&(kind, id))
    }

    pub(crate) fn mark_watched(&mut self, kind: MediaKind, id: TmdbId) {
        self.watched.insert((kind, id));
        self.home_needs_refresh = true;
    }

    #[must_use]
    pub(crate) fn library_mark(&self, kind: MediaKind, id: TmdbId) -> LibraryMark {
        self.library.mark(kind, id)
    }

    #[must_use]
    pub(crate) fn tile_marks(&self, kind: MediaKind, id: TmdbId) -> TileMarks {
        TileMarks { watched: self.is_watched(kind, id), library: self.library_mark(kind, id) }
    }

    /// Catalog tile posters at the size the settings ask for.
    #[must_use]
    pub(crate) fn posters(&self) -> Posters<'_> {
        Posters { images: &self.images, size: self.settings.tmdb.poster_size }
    }

    pub(crate) fn set_list_status(&mut self, card: &WatchCard, status: Option<ListStatus>) {
        let item = card.item();
        self.library.set_status(&item, card.section, status);
        if let Some(db) = &self.db {
            warn_library_write(db_block_on(db.set_library_status(&item, card.section, status)));
        }
    }

    pub(crate) fn set_liked(&mut self, card: &WatchCard, liked: bool) {
        let item = card.item();
        self.library.set_liked(&item, card.section, liked);
        if let Some(db) = &self.db {
            warn_library_write(db_block_on(db.set_library_liked(&item, card.section, liked)));
        }
    }

    pub(crate) fn mark_watching_if_unset(&mut self, card: &WatchCard) {
        let item = card.item();
        if !self.library.mark_watching_if_unset(&item, card.section) {
            return;
        }

        if let Some(db) = &self.db {
            warn_library_write(db_block_on(db.mark_watching_if_unset(&item, card.section)));
        }
    }

    pub(crate) fn persist(&mut self) {
        self.save_error = None;
        let Some(store) = &self.store else {
            return;
        };

        if let Err(error) = store.save(&self.settings) {
            error!(%error, "failed to save settings");
            self.save_error = Some(error.to_string());
        }
    }

    pub(crate) fn clear_tmdb_cache(&mut self) {
        if let Some(db) = &self.db {
            if let Err(error) = db_block_on(db.clear_tmdb()) {
                error!(%error, "failed to clear tmdb cache");
            }
        }
        self.images.clear();
        self.home_needs_refresh = true;
    }

    /// Surface boot failures that would otherwise only show inside the settings drawer.
    pub(crate) fn announce_boot_problems(&mut self, now: f64) {
        if self.load_error.is_some() {
            self.toasts.error(t!("settings.load_error"), now);
        }

        if self.db.is_none() {
            self.toasts.error(t!("error.no_database"), now);
        }
    }

    pub(crate) fn take_home_refresh(&mut self) -> bool {
        std::mem::take(&mut self.home_needs_refresh)
    }

    /// What a TMDB job needs from the current settings.
    #[must_use]
    pub(crate) fn tmdb_ctx(&self) -> jobs::TmdbCtx {
        jobs::TmdbCtx::new(&self.settings, &self.keyless_refusal)
    }

    /// Asks the server at the TMDB proxy address whether it is a Cinebox proxy and needs a key.
    pub(crate) fn ask_tmdb_proxy(&mut self) {
        let proxy_url = self.settings.tmdb.proxy_url.clone();
        let net = jobs::net_config(&self.settings);

        self.found_proxy = None;
        self.proxy_answer.refresh(async move { Ok(jobs::probe_tmdb_proxy(proxy_url, net).await) });
    }

    /// Once a frame: applies the answer to [`Self::ask_tmdb_proxy`], whatever screen the user is on by then.
    pub(crate) fn poll_tmdb_proxy(&mut self) {
        let Some(info) = self.proxy_answer.take_ok() else { return };

        adopt_proxy_info(&mut self.settings.tmdb, info.as_ref());
        self.persist();
        self.found_proxy = info;
    }

    #[must_use]
    pub(crate) fn is_asking_tmdb_proxy(&mut self) -> bool {
        self.proxy_answer.is_pending()
    }

    /// The Cinebox proxy that answered since the last call.
    pub(crate) fn take_found_proxy(&mut self) -> Option<ProxyInfo> {
        self.found_proxy.take()
    }

    /// A proxy that refused a keyless request wants the viewer's key now: the key field and the gate come back.
    pub(crate) fn drop_refused_keyless(&mut self) {
        let is_refused = self.keyless_refusal.take();
        if !is_refused || !self.settings.tmdb.keyless {
            return;
        }

        self.settings.tmdb.keyless = false;
        self.persist();
    }

    /// Starts a sync with TorrServer when `sync_history` is on and none ran in the last `SYNC_INTERVAL`.
    /// `now` is the egui time.
    pub(crate) fn start_torrserver_sync(&mut self, now: f64) {
        if !self.settings.torrserver.sync_history {
            return;
        }

        let is_recent = self.torr_sync_at.is_some_and(|at| now - at < jobs::SYNC_INTERVAL.as_secs_f64());
        if is_recent || self.torr_sync.is_pending() {
            return;
        }

        self.torr_sync_at = Some(now);
        let torr = jobs::TorrCtx::from(&self.settings);
        let tmdb = self.tmdb_ctx();
        self.torr_sync.request(jobs::sync_from_server(torr, tmdb, self.db.clone()));
    }

    /// Takes in a finished sync: badges and list marks for titles started elsewhere, and a home refresh
    /// when the history changed. A failure is only logged.
    pub(crate) fn poll_torrserver_sync(&mut self) {
        let Some(result) = self.torr_sync.take() else {
            return;
        };

        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => {
                warn!(%error, "torrserver sync failed");
                return;
            }
        };

        for card in &outcome.started {
            self.watched.insert((card.kind, card.id));
            self.mark_watching_if_unset(card);
        }

        self.home_needs_refresh |= outcome.changed;
    }
}

/// Users who set up Cinebox before the first-run wizard existed skip it.
fn mark_existing_setup_onboarded(settings: &mut Settings) -> bool {
    let configured = !settings.tmdb.api_key.is_empty();
    if settings.general.onboarded || !configured {
        return false;
    }

    settings.general.onboarded = true;
    true
}

fn open_app_db(settings: &Settings) -> Option<Arc<Store>> {
    match db_block_on(Store::system()) {
        Ok(store) => {
            let sizes = allowed_image_sizes(settings.tmdb.poster_size);
            if let Err(error) = db_block_on(store.maintenance(&sizes)) {
                warn!(%error, "tmdb cache maintenance failed");
            }
            Some(Arc::new(store))
        }
        Err(error) => {
            error!(%error, "app database unavailable");
            None
        }
    }
}

fn warn_library_write(result: Result<(), StoreError>) {
    if let Err(error) = result {
        warn!(%error, "failed to save library entry");
    }
}

/// Run a database future on the shared Tokio runtime.
///
/// The UI thread is outside that runtime, so `Handle::current()` is not available.
pub(crate) fn db_block_on<T>(fut: impl Future<Output = T>) -> T {
    egui_async::bind::ASYNC_RUNTIME.block_on(fut)
}

fn open_settings_store() -> (Option<SettingsStore>, Settings, Option<String>) {
    let store = match SettingsStore::system() {
        Ok(store) => store,
        Err(error) => {
            error!(%error, "settings store unavailable");
            return (None, Settings::default(), Some(error.to_string()));
        }
    };
    match store.load() {
        Ok(settings) => {
            info!(path = %store.path().display(), "settings loaded");
            if !store.path().exists() {
                if let Err(error) = store.save(&settings) {
                    warn!(%error, "could not write default settings");
                }
            }
            (Some(store), settings, None)
        }
        Err(error) => {
            error!(%error, "failed to load settings");
            (Some(store), Settings::default(), Some(error.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use cinebox_core::SecretString;

    use super::*;

    #[test]
    fn configured_install_skips_the_wizard() {
        let mut settings = Settings::default();
        settings.tmdb.api_key = SecretString::from("0123456789abcdef0123456789abcdef");

        assert!(mark_existing_setup_onboarded(&mut settings));
        assert!(settings.general.onboarded);
    }

    #[test]
    fn a_disabled_sync_never_starts() -> Result<(), StoreError> {
        let db = Arc::new(db_block_on(Store::memory())?);
        let mut svc = Services::test_with_db(db);
        svc.settings.torrserver.track_timecode = true;

        svc.start_torrserver_sync(0.0);

        assert!(svc.torr_sync.is_idle());
        assert_eq!(svc.torr_sync_at, None);

        Ok(())
    }

    #[test]
    fn fresh_install_sees_the_wizard() {
        let mut settings = Settings::default();

        assert!(!mark_existing_setup_onboarded(&mut settings));
        assert!(!settings.general.onboarded);
    }
}
