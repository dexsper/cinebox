//! Poster and extra-image download cache that hands out `egui::TextureHandle`s.
//!
//! `slot()` starts a fetch only for tiles that actually paint. GPU textures are
//! generational LRU: anything shown this frame stays, cold entries drop after
//! paint once resident bytes exceed [`TEXTURE_BUDGET`]. Reloads come from
//! SQLite, not the network.
//!
//! A picture of a plugin that is not on the disk waits for its turn, and those on the screen go first: see [`turns`].

mod failures;
mod plugin;
mod retry;
mod turns;

use std::cell::{Cell, RefCell, RefMut};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use cinebox_core::{PosterSize, Store, image_size_key, parse_tmdb_image_url, tmdb_image_url_pieces};
use cinebox_net::NetConfig;
use cinebox_plugins::{PluginId, Poster, Registry};
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use thiserror::Error;
use tokio::sync::Semaphore;
use tracing::warn;

use crate::services::plugins::Plugins;
use crate::title::PosterRef;
use failures::Failures;
use retry::Retry;
use turns::Turns;

pub(crate) use plugin::PictureError;

const KIBIBYTE: usize = 1_024;
/// Cap on decoded GPU pixels. The on-screen working set is never evicted, even
/// if it is larger; this only bounds textures from screens you already left.
const TEXTURE_BUDGET: usize = 256 * KIBIBYTE * KIBIBYTE;
const FAILED_CAP: usize = 256;

#[derive(Debug, Error)]
enum ImageError {
    #[error("cannot download image")]
    Download(#[from] cinebox_tmdb::Error),

    #[error("cannot decode image")]
    Decode(#[from] image::ImageError),
}

/// What came of loading a picture.
enum Outcome {
    Picture(ColorImage),

    /// The log says why.
    Failure,

    /// The cache was cleared before the picture had its turn.
    Unwanted,
}

/// The key of a picture, and the picture unless it failed to load.
type Loaded = (String, Option<ColorImage>);

/// What's in a poster well: texture, in-flight download, or nothing.
#[derive(Clone, Copy)]
pub(crate) enum ImageSlot<'a> {
    Ready(&'a TextureHandle),
    Loading,
    Missing,
}

impl ImageSlot<'_> {
    #[must_use]
    pub(crate) fn or_else(self, fallback: impl FnOnce() -> Self) -> Self {
        match self {
            Self::Missing => fallback(),
            Self::Ready(_) | Self::Loading => self,
        }
    }
}

struct CachedTexture {
    handle: TextureHandle,
    bytes: usize,
    last_used: Cell<u64>,
}

/// How one download reaches the network. The URL itself stays canonical, as the disk cache keys on it.
struct Source {
    net: NetConfig,
    images_base: String,
}

/// Pictures are kept by their URL, those of plugins by the plugin, the size and the URL, or the hash that is left of it.
pub(crate) struct ImageCache {
    textures: HashMap<String, CachedTexture>,
    resident_bytes: usize,
    epoch: Cell<u64>,
    pending: RefCell<HashSet<String>>,
    failed: HashSet<String>,
    /// Loads the pictures of plugins. `None` until the plugins are open.
    registry: Option<Arc<Registry>>,
    /// Which plugins changed, so that their pictures may load now.
    retry: Retry,
    net: NetConfig,
    proxy_url: String,
    images_base: String,
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
    db: Option<Arc<Store>>,
    plugin_turns: Turns,
    plugin_decoders: Arc<Semaphore>,
    plugin_failures: Arc<Failures>,
    /// The memory of [`Self::key()`].
    key: RefCell<String>,
}

impl ImageCache {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::with_db(None)
    }

    #[must_use]
    pub(crate) fn with_db(db: Option<Arc<Store>>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            textures: HashMap::new(),
            resident_bytes: 0,
            epoch: Cell::new(0),
            pending: RefCell::new(HashSet::new()),
            failed: HashSet::new(),
            registry: None,
            retry: Retry::default(),
            net: NetConfig::direct(),
            proxy_url: String::new(),
            images_base: String::new(),
            tx,
            rx,
            db,
            plugin_turns: Turns::default(),
            plugin_decoders: plugin::decoders(),
            plugin_failures: Arc::default(),
            key: RefCell::default(),
        }
    }

    /// `proxy_url` is `TmdbSettings::proxy_url`, empty for the official image host.
    pub(crate) fn poll(&mut self, ctx: &Context, net: &NetConfig, proxy_url: &str) {
        if self.net != *net {
            self.net = net.clone();
        }

        // Images that failed through the old host may load through the new one.
        if self.proxy_url != proxy_url {
            proxy_url.clone_into(&mut self.proxy_url);
            // A proxy the catalog refuses as insecure gets no image traffic either; the official host serves them.
            let is_usable = crate::services::settings_input::tmdb_url_ok(proxy_url);
            self.images_base = if is_usable { cinebox_tmdb::images_base(proxy_url) } else { String::new() };
            self.failed.clear();
        }

        let epoch = self.epoch.get();
        while let Ok((key, image)) = self.rx.try_recv() {
            self.pending.borrow_mut().remove(&key);
            let is_outdated = self.retry.forget(&key);

            let Some(image) = image else {
                if !is_outdated {
                    self.remember_failed(key);
                }

                continue;
            };

            self.failed.remove(&key);
            let bytes = image_bytes(&image);
            let texture = ctx.load_texture(key.clone(), image, TextureOptions::LINEAR);
            self.insert_texture(key, texture, bytes, epoch);
        }
    }

    /// Once a frame. The posters of plugins are missing until the plugins are open. One that failed is asked for again
    /// after its plugin was updated, installed again, turned on or set up in another way.
    pub(crate) fn follow_plugins(&mut self, plugins: &Plugins) {
        if self.registry.is_none() {
            self.registry = plugins.registry().cloned();
        }

        for plugin in self.retry.changed(plugins) {
            self.failed.retain(|key| !is_of_plugin(key, &plugin));
            self.plugin_failures.forget(&plugin);

            let pending = self.pending.borrow();
            let begun = pending.iter().filter(|key| is_of_plugin(key, &plugin));
            self.retry.outdate(begun);
        }
    }

    /// Drop cold textures after this frame's paints, then advance the epoch.
    pub(crate) fn end_frame(&mut self) {
        self.trim();
        self.epoch.set(self.epoch.get().saturating_add(1));
    }

    #[must_use]
    pub(crate) fn slot(&self, url: Option<&str>) -> ImageSlot<'_> {
        self.web(url, false)
    }

    /// Same as [`Self::slot`], but decodes a softened backdrop.
    #[must_use]
    pub(crate) fn backdrop(&self, url: Option<&str>) -> ImageSlot<'_> {
        self.web(url, true)
    }

    #[must_use]
    pub(crate) fn poster_path(&self, poster_path: Option<&str>, size: PosterSize) -> ImageSlot<'_> {
        let Some(url) = tmdb_image_url_pieces(poster_path, size.tmdb_path()) else { return ImageSlot::Missing };

        let url = self.key(url);
        self.slot(Some(&url))
    }

    #[must_use]
    pub(crate) fn poster(&self, poster: PosterRef<'_>, size: PosterSize) -> ImageSlot<'_> {
        let (plugin, poster) = match poster {
            PosterRef::Tmdb(path) => return self.poster_path(Some(path), size),
            PosterRef::Plugin { plugin, poster } => (plugin, poster),
        };

        let Some(registry) = &self.registry else { return ImageSlot::Missing };

        // A hash is no address, so the two do not get in each other's way.
        let name = match poster {
            Poster::Link(url) => url.as_str(),
            Poster::Kept(hash) => hash.as_str(),
        };

        // One address may be another picture for another plugin. Neither an id nor a size has a space, and
        // `is_of_plugin` counts on the order.
        let key = self.key([plugin.as_str(), " ", size.tmdb_path(), " ", name]);
        let frame = self.epoch.get();

        let slot = self.lookup(&key, || {
            let ticket = self.plugin_turns.ticket(plugin, &key, frame);

            self.picture(registry, plugin, poster).load_for_tile(size, ticket)
        });

        if matches!(slot, ImageSlot::Loading) {
            self.plugin_turns.note_seen(&key, frame);
        }

        slot
    }

    /// The `poster` of a card of `plugin`, as a JPEG file for the media session of the OS. `None` while the plugins are
    /// not open.
    pub(crate) fn artwork(
        &self,
        plugin: &PluginId,
        poster: &Poster,
    ) -> Option<impl Future<Output = Result<Arc<[u8]>, PictureError>> + Send + use<>> {
        let registry = self.registry.as_ref()?;

        Some(self.picture(registry, plugin, poster).load_as_artwork())
    }

    fn picture(&self, registry: &Arc<Registry>, plugin: &PluginId, poster: &Poster) -> plugin::Picture {
        plugin::Picture {
            registry: Arc::clone(registry),
            plugin: plugin.clone(),
            poster: poster.clone(),
            decoders: Arc::clone(&self.plugin_decoders),
            failures: Arc::clone(&self.plugin_failures),
        }
    }

    /// Posters are looked for on every frame, so their keys are put together in the memory of the one before.
    fn key<'piece>(&self, pieces: impl IntoIterator<Item = &'piece str>) -> RefMut<'_, String> {
        let mut key = self.key.borrow_mut();
        key.clear();
        key.extend(pieces);

        key
    }

    fn web(&self, url: Option<&str>, soften: bool) -> ImageSlot<'_> {
        let Some(url) = url.filter(|url| !url.is_empty()) else { return ImageSlot::Missing };

        self.lookup(url, || {
            let source = Source { net: self.net.clone(), images_base: self.images_base.clone() };

            load_web(url.to_owned(), soften, source, self.db.clone())
        })
    }

    /// The picture kept under `key`. `load` is called unless it is here, on its way or known to fail, and logs why
    /// it gives none.
    fn lookup<L>(&self, key: &str, load: impl FnOnce() -> L) -> ImageSlot<'_>
    where
        L: Future<Output = Outcome> + Send + 'static,
    {
        if let Some(entry) = self.textures.get(key) {
            entry.last_used.set(self.epoch.get());
            return ImageSlot::Ready(&entry.handle);
        }

        if self.pending.borrow().contains(key) {
            return ImageSlot::Loading;
        }

        if self.failed.contains(key) {
            return ImageSlot::Missing;
        }

        self.start(key.to_owned(), load());

        ImageSlot::Loading
    }

    fn start(&self, key: String, loading: impl Future<Output = Outcome> + Send + 'static) {
        self.pending.borrow_mut().insert(key.clone());
        let tx = self.tx.clone();

        egui_async::bind::ASYNC_RUNTIME.spawn(async move {
            let image = match loading.await {
                Outcome::Picture(image) => Some(image),
                Outcome::Failure => None,
                // It may have been asked for anew since, and that one is still on its way.
                Outcome::Unwanted => return,
            };

            // The cache was dropped while the image loaded, so nothing waits for it or needs a repaint.
            if tx.send((key, image)).is_err() {
                return;
            }

            request_repaint();
        });
    }

    pub(crate) fn clear(&mut self) {
        self.textures.clear();
        self.resident_bytes = 0;
        self.pending.borrow_mut().clear();
        self.plugin_turns.forget_waiting();
        self.failed.clear();
        self.plugin_failures = Arc::default();
        self.retry = Retry::default();
    }

    fn insert_texture(&mut self, url: String, handle: TextureHandle, bytes: usize, epoch: u64) {
        if let Some(old) = self.textures.remove(&url) {
            self.resident_bytes = self.resident_bytes.saturating_sub(old.bytes);
        }

        self.resident_bytes = self.resident_bytes.saturating_add(bytes);
        self.textures.insert(url, CachedTexture { handle, bytes, last_used: Cell::new(epoch) });
    }

    fn remember_failed(&mut self, url: String) {
        if self.failed.len() >= FAILED_CAP {
            self.failed.clear();
        }

        self.failed.insert(url);
    }

    fn trim(&mut self) {
        if self.resident_bytes <= TEXTURE_BUDGET {
            return;
        }

        let epoch = self.epoch.get();
        let residents = self.textures.iter().map(|(url, entry)| Resident {
            url,
            bytes: entry.bytes,
            last_used: entry.last_used.get(),
        });
        let cold = victims(residents, epoch, self.resident_bytes, TEXTURE_BUDGET);

        for url in cold {
            let Some(entry) = self.textures.remove(&url) else { continue };

            self.resident_bytes = self.resident_bytes.saturating_sub(entry.bytes);
        }
    }
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for ImageCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImageCache")
            .field("textures", &self.textures.len())
            .field("resident_bytes", &self.resident_bytes)
            .field("epoch", &self.epoch.get())
            .field("pending", &self.pending.borrow().len())
            .field("failed", &self.failed.len())
            .field("has_db", &self.db.is_some())
            .finish_non_exhaustive()
    }
}

/// Whether `key` stands for a picture of `plugin`.
fn is_of_plugin(key: &str, plugin: &PluginId) -> bool {
    key.strip_prefix(plugin.as_str()).is_some_and(|rest| rest.starts_with(' '))
}

struct Resident<'a> {
    url: &'a str,
    bytes: usize,
    last_used: u64,
}

fn victims<'a>(items: impl Iterator<Item = Resident<'a>>, epoch: u64, mut total: usize, budget: usize) -> Vec<String> {
    if total <= budget {
        return Vec::new();
    }

    let mut cold: Vec<Resident<'a>> = items.filter(|item| item.last_used < epoch).collect();
    cold.sort_unstable_by(|left, right| left.last_used.cmp(&right.last_used).then(right.bytes.cmp(&left.bytes)));

    let mut out = Vec::new();
    for item in cold {
        if total <= budget {
            break;
        }

        total = total.saturating_sub(item.bytes);
        out.push(item.url.to_owned());
    }

    out
}

fn image_bytes(image: &ColorImage) -> usize {
    image.pixels.len().saturating_mul(4)
}

fn request_repaint() {
    if let Some(ctx) = egui_async::bind::CTX.get() {
        ctx.request_repaint();
    }
}

async fn load_web(url: String, soften: bool, source: Source, db: Option<Arc<Store>>) -> Outcome {
    match load_image(url.clone(), soften, source, db).await {
        Ok(image) => Outcome::Picture(image),
        Err(error) => {
            warn!(error = &error as &dyn std::error::Error, url, "image failed to load");
            Outcome::Failure
        }
    }
}

async fn load_image(
    url: String,
    soften: bool,
    source: Source,
    db: Option<Arc<Store>>,
) -> Result<ColorImage, ImageError> {
    let cached = match db.as_deref().zip(cache_key(&url, soften)) {
        // A missing or unreadable row only means the image comes from the network again.
        Some((store, (key, path))) => store.get_image(&key, &path).await.ok().flatten(),
        None => None,
    };

    if let Some(bytes) = cached {
        return decode(&bytes);
    }

    download(url, soften, source, db).await
}

async fn download(url: String, soften: bool, source: Source, db: Option<Arc<Store>>) -> Result<ColorImage, ImageError> {
    let downloaded = cinebox_tmdb::download_image(&url, &source.images_base, &source.net).await?;
    let bytes = if soften { soften_or_keep(downloaded) } else { downloaded };

    let Some((store, (key, path))) = db.as_deref().zip(cache_key(&url, soften)) else { return decode(&bytes) };

    if let Err(error) = store.put_image(&key, &path, &bytes).await {
        warn!(%error, "failed to persist tmdb image");
    }

    decode(&bytes)
}

/// The size key and path a TMDB image is cached under; `None` for any other URL.
fn cache_key(url: &str, soften: bool) -> Option<(String, String)> {
    let (size, path) = parse_tmdb_image_url(url)?;

    Some((image_size_key(&size, soften), path))
}

fn soften_or_keep(bytes: Vec<u8>) -> Vec<u8> {
    match crate::widgets::backdrop::soften(&bytes) {
        Ok(softened) => softened,
        Err(error) => {
            warn!(error = &error as &dyn std::error::Error, "backdrop soften failed");
            bytes
        }
    }
}

fn decode(bytes: &[u8]) -> Result<ColorImage, ImageError> {
    let decoded = image::load_from_memory(bytes)?.into_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];

    Ok(ColorImage::from_rgba_unmultiplied(size, &decoded))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use cinebox_core::{Settings, UiLanguage};
    use httpmock::{Mock, MockServer};

    use super::*;
    use crate::services::db_block_on;
    use crate::services::plugins::tests::TestPlugin;

    /// Any picture is ready or failed long before that.
    const PATIENCE: Duration = Duration::from_secs(20);

    /// Many more than a plugin may load at once.
    const SLOW_PICTURES: usize = 30;

    const PLUGIN: &str = r#"
import { definePlugin } from "cinebox";

export default definePlugin({
  id: "test.films",
  name: "Films",
  version: "1.0.0",
  api: 1,
  settings: { server: { type: "url", title: "Server" }, token: { type: "secret", title: "Token" } },
  extensions: { sections: { films: { title: "Films", load: () => ({ items: [] }) } } },
});
"#;

    /// The pictures of an installed plugin and the server that they are on.
    struct Gallery {
        cache: ImageCache,

        installed: TestPlugin,

        settings: Settings,

        server: MockServer,

        plugin: PluginId,
    }

    impl Gallery {
        /// In the first frame of the app. `name` has to differ from the names in the other tests.
        fn new(name: &str) -> Self {
            let server = MockServer::start();
            let installed = TestPlugin::with_code(name, PLUGIN);
            let plugin = PluginId::parse("test.films").unwrap();
            let address = server.base_url().into();
            db_block_on(installed.registry().set_setting(&plugin, "server", address)).unwrap();

            let settings = Settings::default();
            let mut gallery = Self { cache: ImageCache::new(), installed, settings, server, plugin };
            gallery.follow();

            gallery
        }

        /// As in the next frame of the app.
        fn follow(&mut self) {
            let plugins = &mut self.installed.plugins;
            plugins.poll(&self.settings);
            let _is_changed = plugins.refresh_sections();

            self.cache.follow_plugins(plugins);
        }

        fn serve(&self, status: u16, body: &[u8]) -> Mock<'_> {
            self.server.mock(|when, then| {
                when.path("/1");
                then.status(status).body(body);
            })
        }

        /// For [`Self::show_slow()`]. They take a while and do not exist.
        fn serve_slowly(&self) -> Mock<'_> {
            self.server.mock(|when, then| {
                when.path_prefix("/slow/");
                then.status(404).delay(Duration::from_millis(400));
            })
        }

        fn slot(&self) -> ImageSlot<'_> {
            self.slot_of("/1")
        }

        fn slot_of(&self, path: &str) -> ImageSlot<'_> {
            let poster = Poster::parse(&self.server.url(path)).unwrap();
            let poster = PosterRef::Plugin { plugin: &self.plugin, poster: &poster };

            self.cache.poster(poster, PosterSize::W342)
        }

        fn show_slow(&self) {
            for number in 0..SLOW_PICTURES {
                assert!(matches!(self.slot_of(&format!("/slow/{number}")), ImageSlot::Loading));
            }
        }

        /// Frames until the picture is there or known to have failed.
        fn wait(&mut self) {
            let started_at = Instant::now();
            let ctx = Context::default();

            while matches!(self.slot(), ImageSlot::Loading) {
                self.frame(&ctx, started_at);
            }

            ctx.tex_manager().write().take_delta().clear();
        }

        /// Frames that show no picture, until all that were asked for have come.
        fn wait_unseen(&mut self) {
            let started_at = Instant::now();
            let ctx = Context::default();

            while !self.cache.pending.borrow().is_empty() {
                self.frame(&ctx, started_at);
            }
        }

        fn frame(&mut self, ctx: &Context, started_at: Instant) {
            next_frame(&mut self.cache, ctx, "", started_at);
        }
    }

    /// From the end of one frame to the start of the next one.
    fn next_frame(cache: &mut ImageCache, ctx: &Context, proxy_url: &str, started_at: Instant) {
        assert!(started_at.elapsed() < PATIENCE, "the picture is still loading");
        cache.end_frame();
        std::thread::sleep(Duration::from_millis(5));
        cache.poll(ctx, &NetConfig::direct(), proxy_url);
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut file = std::io::Cursor::new(Vec::new());
        let picture = image::DynamicImage::new_rgb8(width, height);
        picture.write_to(&mut file, image::ImageFormat::Png).unwrap();

        file.into_inner()
    }

    #[test]
    fn a_picture_of_a_plugin_is_shown() {
        let mut gallery = Gallery::new("shown-picture");
        gallery.serve(200, &png(40, 20));

        gallery.wait();

        let ImageSlot::Ready(texture) = gallery.slot() else { panic!("the picture is missing") };
        assert_eq!(texture.size(), [40, 20]);
    }

    #[test]
    fn a_picture_of_a_plugin_that_failed_is_not_asked_for_again() {
        let mut gallery = Gallery::new("failed-picture");
        let served = gallery.serve(404, b"").id();

        gallery.wait();

        assert!(matches!(gallery.slot(), ImageSlot::Missing));
        assert_eq!(Mock::new(served, &gallery.server).calls(), 1);
    }

    #[test]
    fn a_picture_that_failed_is_asked_for_again_once_its_plugin_has_changed() {
        let mut gallery = Gallery::new("retried-picture");
        gallery.follow();
        let failing = gallery.serve(404, b"").id();
        gallery.wait();
        Mock::new(failing, &gallery.server).delete();
        gallery.serve(200, &png(40, 20));

        db_block_on(gallery.installed.registry().set_setting(&gallery.plugin, "token", "x".into())).unwrap();
        gallery.follow();
        gallery.wait();

        assert!(matches!(gallery.slot(), ImageSlot::Ready(_)));
    }

    #[test]
    fn a_picture_that_failed_while_its_plugin_was_off_is_asked_for_once_it_is_on() {
        let mut gallery = Gallery::new("off-picture");
        gallery.serve(200, &png(40, 20));
        db_block_on(gallery.installed.registry().turn_off(&gallery.plugin)).unwrap();
        gallery.follow();
        gallery.wait();
        let while_off = matches!(gallery.slot(), ImageSlot::Missing);

        db_block_on(gallery.installed.registry().turn_on(&gallery.plugin)).unwrap();
        gallery.follow();
        gallery.wait();

        assert!(while_off, "nothing is downloaded for it");
        assert!(matches!(gallery.slot(), ImageSlot::Ready(_)));
    }

    #[test]
    fn a_failure_from_before_the_change_does_not_count() {
        let mut gallery = Gallery::new("late-failure");
        gallery.follow();
        gallery.serve(404, b"");
        assert!(matches!(gallery.slot(), ImageSlot::Loading));

        db_block_on(gallery.installed.registry().set_setting(&gallery.plugin, "token", "x".into())).unwrap();
        gallery.follow();
        gallery.wait_unseen();

        assert!(gallery.cache.failed.is_empty());
    }

    #[test]
    fn another_language_changes_nothing_for_pictures_that_failed() {
        let mut gallery = Gallery::new("language-picture");
        gallery.follow();
        gallery.serve(404, b"");
        gallery.wait();

        gallery.settings.general.language = UiLanguage::Russian;
        gallery.follow();

        assert!(matches!(gallery.slot(), ImageSlot::Missing));
    }

    #[test]
    fn a_poster_on_the_screen_goes_before_those_scrolled_past() {
        let mut gallery = Gallery::new("scrolled-past");
        gallery.serve(200, &png(40, 20));
        let slow = gallery.serve_slowly().id();
        gallery.show_slow();

        gallery.wait();
        let before_it = Mock::new(slow, &gallery.server).calls();
        gallery.wait_unseen();
        let in_all = Mock::new(slow, &gallery.server).calls();

        assert!(matches!(gallery.slot(), ImageSlot::Ready(_)));
        assert!(before_it < SLOW_PICTURES, "it went last");
        assert_eq!(in_all, SLOW_PICTURES, "each is asked for once, also the ones left behind");
    }

    #[test]
    fn posters_of_tmdb_do_not_wait_for_each_other() {
        let server = MockServer::start();
        let hanging = server.mock(|when, then| {
            when.path_prefix("/t/p/w342/");
            then.status(404).delay(Duration::from_secs(10));
        });
        let proxy_url = server.base_url();
        let mut cache = ImageCache::new();
        let ctx = Context::default();
        let started_at = Instant::now();
        next_frame(&mut cache, &ctx, &proxy_url, started_at);
        for number in 0..60 {
            let path = format!("/{number}.jpg");
            assert!(matches!(cache.poster(PosterRef::Tmdb(&path), PosterSize::W342), ImageSlot::Loading));
        }

        while hanging.calls() < 60 {
            next_frame(&mut cache, &ctx, &proxy_url, started_at);
        }

        assert_eq!(cache.pending.borrow().len(), 60, "none has come yet");
    }

    #[test]
    fn a_picture_that_waits_is_asked_for_anew_after_the_cache_was_cleared() {
        let mut gallery = Gallery::new("cleared");
        gallery.serve_slowly();
        gallery.show_slow();

        gallery.cache.clear();
        gallery.show_slow();
        gallery.wait_unseen();

        assert_eq!(gallery.cache.failed.len(), SLOW_PICTURES);
    }

    #[test]
    fn a_picture_of_a_plugin_waits_for_the_plugins_to_open() {
        let cache = ImageCache::new();
        let plugin = PluginId::parse("test.films").unwrap();
        let poster = Poster::parse("https://img.test/1.jpg").unwrap();
        let poster = PosterRef::Plugin { plugin: &plugin, poster: &poster };

        let slot = cache.poster(poster, PosterSize::W342);

        assert!(matches!(slot, ImageSlot::Missing));
        assert!(cache.failed.is_empty(), "it is loaded once they are open");
    }

    #[test]
    fn a_poster_of_tmdb_is_kept_under_its_address() {
        let cache = ImageCache::new();
        cache.pending.borrow_mut().insert(String::from("https://image.tmdb.org/t/p/w342/a.jpg"));

        let slot = cache.poster(PosterRef::Tmdb("/a.jpg"), PosterSize::W342);

        assert!(matches!(slot, ImageSlot::Loading));
    }

    fn item(url: &'static str, bytes: usize, last_used: u64) -> Resident<'static> {
        Resident { url, bytes, last_used }
    }

    #[test]
    fn empty_url_is_missing() {
        let cache = ImageCache::new();
        assert!(matches!(cache.slot(None), ImageSlot::Missing));
        assert!(matches!(cache.slot(Some("")), ImageSlot::Missing));
    }

    #[test]
    fn pending_url_is_loading() {
        let cache = ImageCache::new();
        cache.pending.borrow_mut().insert(String::from("https://img/a.jpg"));

        assert!(matches!(cache.slot(Some("https://img/a.jpg")), ImageSlot::Loading));
    }

    #[test]
    fn failed_url_is_missing() {
        let mut cache = ImageCache::new();
        cache.failed.insert(String::from("https://img/a.jpg"));
        assert!(matches!(cache.slot(Some("https://img/a.jpg")), ImageSlot::Missing));
    }

    #[test]
    fn missing_falls_back_lazily() {
        let mut called = false;
        let missed = ImageSlot::Missing.or_else(|| {
            called = true;
            ImageSlot::Loading
        });
        assert!(matches!(missed, ImageSlot::Loading));
        assert!(called);

        called = false;
        let kept = ImageSlot::Loading.or_else(|| {
            called = true;
            ImageSlot::Missing
        });
        assert!(matches!(kept, ImageSlot::Loading));
        assert!(!called);
    }

    #[test]
    fn under_budget_keeps_cold() {
        let items = [item("old", 10, 0), item("hot", 10, 1)];
        let drop = victims(items.into_iter(), 1, 20, 32);
        assert_eq!(drop, [] as [String; 0]);
    }

    #[test]
    fn over_budget_drops_cold_not_hot() {
        let items = [item("hot", 80, 2), item("older", 30, 0), item("old", 20, 1)];
        let drop = victims(items.into_iter(), 2, 130, 100);
        assert_eq!(drop, vec![String::from("older")]);
    }

    #[test]
    fn hot_working_set_can_exceed_budget() {
        let items = [item("a", 80, 3), item("b", 80, 3)];
        let drop = victims(items.into_iter(), 3, 160, 100);
        assert_eq!(drop, [] as [String; 0]);
    }

    #[test]
    fn same_generation_drops_larger_first() {
        let items = [item("small", 10, 0), item("big", 50, 0)];
        let drop = victims(items.into_iter(), 1, 60, 40);
        assert_eq!(drop, vec![String::from("big")]);
    }
}
