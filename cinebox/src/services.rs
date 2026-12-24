//! Shared services owned by the thin app dispatcher. Screens borrow this.

pub(crate) mod discovery;
pub(crate) mod images;
pub(crate) mod jobs;
mod kept_cards;
pub(crate) mod last_sources;
pub(crate) mod library;
pub(crate) mod plugins;
mod save_queue;
pub(crate) mod settings_input;
pub(crate) mod tmdb_cards;
pub(crate) mod toasts;
pub(crate) mod watch_saves;
pub(crate) mod youtube;

use std::collections::HashSet;
use std::convert::Infallible;
use std::error::Error;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use cinebox_core::{LibraryMark, ListStatus, Settings, SettingsStore, Store, StoreError, allowed_image_sizes};
use cinebox_player::{Features, Player};
use cinebox_tmdb::ProxyInfo;
use egui::Context;
use egui_async::Bind;
use rust_i18n::t;
use tokio::task::JoinHandle;
use tracing::{error, info, warn};

use crate::platform::FilePick;
use crate::screens::play::WatchCard;
use crate::services::images::ImageCache;
use crate::services::kept_cards::{KeptCards, StoredCards};
use crate::services::last_sources::LastSources;
use crate::services::library::Library;
use crate::services::plugins::Plugins;
use crate::services::settings_input::adopt_proxy_info;
use crate::services::tmdb_cards::TmdbCards;
use crate::services::toasts::Toasts;
use crate::services::watch_saves::{WatchSaves, WatchWrite};
use crate::title::{PluginCard, TitleId, TitleKey, TitleRef};
use crate::widgets::poster::{Posters, TileMarks};

/// How long the end of the app waits for what is not on the disk yet.
const EXIT_PATIENCE: Duration = Duration::from_secs(3);

pub(crate) struct Services {
    pub settings: Settings,
    pub store: Option<SettingsStore>,
    pub db: Option<Arc<Store>>,
    pub load_error: Option<String>,
    pub save_error: Option<String>,
    pub images: ImageCache,
    pub tmdb_cards: TmdbCards,
    pub toasts: Toasts,
    pub player: Option<Arc<dyn Player>>,
    pub library: Library,
    /// One for the app, so that the TV player it loads serves every trailer.
    pub youtube: Arc<cinebox_youtube::Resolver>,
    pub plugins: Plugins,
    pub last_sources: LastSources,
    /// Whoever reads where a title was left waits for it first. The history is read together with what is still in here.
    pub watch_saves: WatchSaves,
    kept_cards: KeptCards,
    /// How the file dialog ended, until the page that opened it takes this.
    pub picked_file: Option<FilePick>,
    watched: HashSet<TitleId>,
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
        let tmdb_cards = TmdbCards::with_db(db.clone());
        let plugins = Plugins::system(&settings);
        let watched_keys = db.as_ref().and_then(|db| db_block_on(db.watched_keys()).ok());
        let watched_keys = watched_keys.unwrap_or_default();
        let watched = watched_keys.into_iter().map(|(kind, id)| TitleId::Tmdb { kind, id }).collect();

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
            tmdb_cards,
            toasts: Toasts::default(),
            player,
            library,
            youtube: youtube::resolver(),
            plugins,
            last_sources: LastSources::default(),
            watch_saves: WatchSaves::default(),
            kept_cards: KeptCards::default(),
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
            images: ImageCache::with_db(Some(Arc::clone(&db))),
            tmdb_cards: TmdbCards::with_db(Some(db)),
            toasts: Toasts::default(),
            player: None,
            library: Library::default(),
            youtube: Arc::new(cinebox_youtube::Resolver::new("http://127.0.0.1:9", None)),
            plugins: Plugins::new(None),
            last_sources: LastSources::default(),
            watch_saves: WatchSaves::default(),
            kept_cards: KeptCards::default(),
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
    pub(crate) fn is_watched<'a>(&self, title: impl Into<TitleRef<'a>>) -> bool {
        let title = title.into();

        self.watched.contains(&title as &dyn TitleKey)
    }

    pub(crate) fn mark_watched(&mut self, title: impl Into<TitleId>) {
        self.watched.insert(title.into());
        self.home_needs_refresh = true;
    }

    /// Does not wait for the disk, and Home shows it at once: see [`WatchSaves::push`].
    pub(crate) fn save_watched(&mut self, writes: impl IntoIterator<Item = WatchWrite>) -> Option<JoinHandle<()>> {
        let saving = self.watch_saves.push(writes, self.db.as_ref(), self.plugins.registry());
        self.home_needs_refresh |= saving.is_some();

        saving
    }

    #[must_use]
    pub(crate) fn library_mark<'a>(&self, title: impl Into<TitleRef<'a>>) -> LibraryMark {
        self.library.mark(title)
    }

    #[must_use]
    pub(crate) fn tile_marks<'a>(&self, title: impl Into<TitleRef<'a>>) -> TileMarks {
        let title = title.into();

        TileMarks { watched: self.is_watched(title), library: self.library_mark(title) }
    }

    /// Tile posters at the size the settings ask for.
    #[must_use]
    pub(crate) fn posters(&self) -> Posters<'_> {
        Posters { images: &self.images, size: self.settings.tmdb.poster_size }
    }

    pub(crate) fn set_list_status(&mut self, card: &WatchCard, status: Option<ListStatus>) {
        self.library.set_status(card, status);

        match card {
            WatchCard::Tmdb { item, section } => self.write_library(|db| db.set_library_status(item, *section, status)),
            WatchCard::Plugin(card) => self.save_card_mark(card),
        }
    }

    pub(crate) fn set_liked(&mut self, card: &WatchCard, liked: bool) {
        self.library.set_liked(card, liked);

        match card {
            WatchCard::Tmdb { item, section } => self.write_library(|db| db.set_library_liked(item, *section, liked)),
            WatchCard::Plugin(card) => self.save_card_mark(card),
        }
    }

    pub(crate) fn mark_watching_if_unset(&mut self, card: &WatchCard) {
        if !self.library.mark_watching_if_unset(card) {
            return;
        }

        match card {
            WatchCard::Tmdb { item, section } => self.write_library(|db| db.mark_watching_if_unset(item, *section)),
            WatchCard::Plugin(card) => self.save_card_mark(card),
        }
    }

    fn write_library<'a, F>(&'a self, write: impl FnOnce(&'a Store) -> F)
    where
        F: Future<Output = Result<(), StoreError>>,
    {
        let Some(db) = self.db.as_deref() else { return };

        if let Err(error) = db_block_on(write(db)) {
            warn!(%error, "failed to save library entry");
        }
    }

    fn save_card_mark(&mut self, card: &PluginCard) {
        // Until the marks on the disk are known, the library keeps the change to put it on top of them.
        let Some(mark) = self.library.settled_mark(card) else {
            self.kept_cards.retry();
            return;
        };

        if let Some(registry) = self.plugins.registry() {
            self.kept_cards.save_mark(registry, card.clone(), mark);
        }
    }

    /// Once a frame, after the plugins: takes in the marks and the history of their cards when the disk gives them.
    pub(crate) fn poll_kept_cards(&mut self) {
        if let Some(stored) = self.kept_cards.poll(self.plugins.registry()) {
            self.add_stored_cards(stored);
        }
    }

    fn add_stored_cards(&mut self, stored: StoredCards) {
        let StoredCards { marked, watched } = stored;
        self.watched.extend(watched);

        for card in self.library.add_cards(marked) {
            self.save_card_mark(&card);
        }
    }

    /// Before the app exits: what the user has just watched or done with cards of plugins gets to the disk, and the
    /// plugins stop.
    pub(crate) fn close(&mut self) {
        let saving = async { tokio::time::timeout(EXIT_PATIENCE, self.finish_saving()).await };

        if db_block_on(saving).is_err() {
            warn!("the disk is too slow, the last changes may be lost");
        }

        self.plugins.close();
    }

    async fn finish_saving(&mut self) {
        self.settle_card_marks().await;
        self.kept_cards.finish().await;
        self.last_sources.finish().await;
        self.watch_saves.finish().await;
    }

    // Early changes wait for the marks on the disk, and there is no frame any more to take those in.
    async fn settle_card_marks(&mut self) {
        if !self.library.has_unsettled_changes() {
            return;
        }

        let Some(registry) = self.plugins.registry() else { return };

        match kept_cards::read(registry).await {
            Ok(stored) => self.add_stored_cards(stored),
            Err(error) => {
                let error: &dyn Error = &error;
                warn!(error, "failed to read the marks of plugin cards, the changes of them are lost");
            }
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
        // Before the database, which an answer on its way would be written to again.
        self.tmdb_cards.forget();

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

    /// Once a frame, after the screens: see [`TmdbCards::end_frame`].
    pub(crate) fn load_tmdb_cards(&mut self, ctx: &Context) {
        self.tmdb_cards.end_frame(ctx, &self.settings, &self.keyless_refusal);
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
            self.watched.insert(TitleId::from(card.id()));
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
    use cinebox_core::{CatalogItem, MediaKind, SecretString, Section, TmdbId};

    use super::*;
    use crate::title::{plugin_card, plugin_title};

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

    fn matrix() -> TitleId {
        TitleId::Tmdb { kind: MediaKind::Movie, id: TmdbId::new(603) }
    }

    fn matrix_card() -> WatchCard {
        let item = CatalogItem {
            id: TmdbId::new(603),
            kind: MediaKind::Movie,
            title: String::from("The Matrix"),
            year: Some(1999),
            vote: None,
            poster_path: None,
        };

        WatchCard::Tmdb { item, section: Section::Movies }
    }

    fn card(item: &str) -> WatchCard {
        WatchCard::Plugin(Box::new(plugin_card(item)))
    }

    #[test]
    fn a_card_of_a_plugin_has_the_marks_of_a_tile() -> Result<(), StoreError> {
        let db = Arc::new(db_block_on(Store::memory())?);
        let mut svc = Services::test_with_db(db);
        svc.mark_watched(plugin_title("ch-101"));
        svc.set_liked(&card("ch-101"), true);

        let marks = svc.tile_marks(&plugin_title("ch-101"));

        assert!(marks.watched);
        assert!(marks.library.liked);

        Ok(())
    }

    #[test]
    fn a_watched_title_leaves_a_card_with_the_same_id_unwatched() -> Result<(), StoreError> {
        let db = Arc::new(db_block_on(Store::memory())?);
        let mut svc = Services::test_with_db(db);

        svc.mark_watched(matrix());

        assert!(svc.is_watched(&matrix()));
        assert!(!svc.is_watched(&plugin_title("603")));

        Ok(())
    }

    #[test]
    fn a_title_goes_to_the_database_and_a_card_of_a_plugin_does_not() -> Result<(), StoreError> {
        let db = Arc::new(db_block_on(Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));

        svc.set_list_status(&matrix_card(), Some(ListStatus::Planned));
        svc.set_list_status(&card("ch-101"), Some(ListStatus::Planned));

        let entries = db_block_on(db.library_entries())?;
        let ids: Vec<TmdbId> = entries.iter().map(|entry| entry.item.id).collect();
        assert_eq!(ids, vec![TmdbId::new(603)]);

        Ok(())
    }

    #[test]
    fn fresh_install_sees_the_wizard() {
        let mut settings = Settings::default();

        assert!(!mark_existing_setup_onboarded(&mut settings));
        assert!(!settings.general.onboarded);
    }
}
