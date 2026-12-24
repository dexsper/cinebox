//! Pictures of plugin cards. The app loads them itself, so no plugin is started for one.

use std::collections::HashMap;
use std::error::Error;
use std::future::ready;
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use url::Url;

use super::{Inner, Registry};
use crate::host::web::{Access, FetchError, fetch_picture};
use crate::manifest::PluginId;
use crate::section::{PictureHash, Poster};
use crate::store::{CachedPicture, PictureKey};

/// How many pictures of one plugin are downloaded at once. Any more wait, and the first come is the first served.
pub const MAX_PARALLEL_IMAGES: usize = 6;

/// Nobody waits for the newer one of two pictures, so they come one by one and take no place from the missing ones.
const MAX_RENEWALS: usize = 1;

const JPEG_START: &[u8] = b"\xFF\xD8\xFF";
const PNG_START: &[u8] = b"\x89PNG\r\n\x1A\n";

/// Why there is no picture. None of the texts holds the address, which may carry a token.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ImageError {
    #[error("{0} is not installed, and the picture was not kept")]
    NotInstalled(PluginId),

    #[error("{0} is turned off, and the picture was not kept")]
    TurnedOff(PluginId),

    /// Until the plugin, installed again, gives the card anew.
    #[error("the picture was not kept, and its address went away with {0}")]
    Lost(PluginId),

    #[error(transparent)]
    Fetch(#[from] FetchError),

    #[error("the server answered {0} and gave no picture")]
    Status(u16),

    #[error("the server gave something else than a JPEG, PNG or WebP picture")]
    NotAPicture,

    #[error("the picture was not kept, and nobody wants it any more")]
    Unwanted,
}

/// One queue for each plugin, so a server that does not answer holds up only the pictures of its own plugin.
#[derive(Debug, Default)]
pub(super) struct PictureQueues {
    // Entries are only put in, and whole, so a poisoned lock still holds a valid map.
    queues: Mutex<HashMap<PluginId, Arc<Queue>>>,
}

#[derive(Debug)]
struct Queue {
    /// Pictures that somebody waits for.
    missing: Semaphore,

    old: Semaphore,
}

/// Downloads of newer pictures, which nobody waits for. They end with the registry, or they would keep its folder.
#[derive(Debug, Default)]
pub(super) struct Renewals {
    // A panic cannot leave it half changed, so a poisoned lock still holds a valid set.
    tasks: Mutex<JoinSet<()>>,
}

impl PictureQueues {
    fn of(&self, plugin: &PluginId) -> Arc<Queue> {
        let mut queues = self.queues.lock().unwrap_or_else(PoisonError::into_inner);

        Arc::clone(queues.entry(plugin.clone()).or_default())
    }
}

impl Default for Queue {
    fn default() -> Self {
        Self { missing: Semaphore::new(MAX_PARALLEL_IMAGES), old: Semaphore::new(MAX_RENEWALS) }
    }
}

impl Renewals {
    fn tasks(&self) -> MutexGuard<'_, JoinSet<()>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, renewal: impl Future<Output = ()> + Send + 'static, runtime: &Handle) {
        let mut tasks = self.tasks();

        // Those that have ended would stay in the set until somebody asks for them.
        while let Some(ended) = tasks.try_join_next() {
            if let Err(error) = ended {
                tracing::error!(%error, "a picture was not renewed");
            }
        }

        tasks.spawn_on(renewal, runtime);
    }

    /// Gives up those that go on and waits for their end.
    pub(super) async fn stop(&self) {
        let mut tasks = mem::take(&mut *self.tasks());

        tasks.shutdown().await;
    }
}

impl Inner {
    /// `None` also when the database cannot be read: the network may still have the picture.
    async fn cached_picture(&self, key: &PictureKey<'_>) -> Option<CachedPicture> {
        let cached = self.store.picture(key).await;

        cached.unwrap_or_else(|error| {
            let error: &dyn Error = &error;
            tracing::warn!(plugin = %key.plugin, error, "cannot look for a picture in the database");

            None
        })
    }

    /// Where the pictures of `plugin` may be downloaded from, if they may be now.
    fn picture_access(&self, plugin: &PluginId) -> Result<Access, ImageError> {
        let record = self.ledger.get(plugin).ok_or_else(|| ImageError::NotInstalled(plugin.clone()))?;

        if !record.is_on {
            return Err(ImageError::TurnedOff(plugin.clone()));
        }

        Ok(record.current.configuration(self.language()).access)
    }

    /// Downloads the picture at `url` once `queue` has a place, and keeps it under `key`.
    async fn load_picture(&self, key: PictureKey<'_>, url: &Url, queue: &Semaphore) -> Result<Vec<u8>, ImageError> {
        // Waiting fails only for a closed queue, and nothing closes this one. The place is given back only when the
        // picture is kept, so that no more than these wait for the disk in memory.
        let _place = queue.acquire().await;

        let bytes = self.download_picture(key.plugin, url).await?;

        if let Err(error) = self.store.keep_picture(&key, &bytes).await {
            let error: &dyn Error = &error;
            tracing::warn!(plugin = %key.plugin, error, "cannot keep a picture, it is downloaded again the next time");
        }

        Ok(bytes)
    }

    /// Puts what the server has now in the place of an old picture, which stays when that fails.
    async fn renew_picture(&self, plugin: &PluginId, url: &Url) {
        let key = PictureKey { plugin, address: &PictureHash::of(url) };

        match self.store.claim_renewal(&key).await {
            Ok(true) => {}
            // Somebody else asks the server already.
            Ok(false) => return,
            Err(error) => {
                let error: &dyn Error = &error;
                tracing::warn!(%plugin, error, "cannot note that a picture is renewed, the old one stays");

                return;
            }
        }

        if let Err(error) = self.load_picture(key, url, &self.pictures.of(plugin).old).await {
            tracing::debug!(%plugin, %error, "there is no newer picture, the old one stays");
        }
    }

    async fn download_picture(&self, plugin: &PluginId, url: &Url) -> Result<Vec<u8>, ImageError> {
        // Asked only now: the plugin may have been turned off or removed while the picture waited for its place.
        let access = self.picture_access(plugin)?;
        let answer = fetch_picture(&self.net, &access, url.clone()).await?;

        if !(200..300).contains(&answer.status) {
            return Err(ImageError::Status(answer.status));
        }

        if !is_picture(&answer.body) {
            return Err(ImageError::NotAPicture);
        }

        Ok(answer.body)
    }
}

impl Registry {
    /// The `poster` of a card of `plugin` as its server gave it: a JPEG, PNG or WebP file. It is kept in the database,
    /// and one that is there is given also when the plugin is turned off or not installed any more. Nothing is
    /// downloaded for such a plugin.
    ///
    /// Of a picture that has been there for a month the server may have a newer one. The one that is there is given all
    /// the same, without waiting for the server, and the newer one the next time.
    pub async fn image(&self, plugin: &PluginId, poster: &Poster) -> Result<Vec<u8>, ImageError> {
        self.image_in_turn(plugin, poster, ready(Some(()))).await
    }

    /// As [`Self::image`], for an app that decides itself what is downloaded first. Only a picture that is not in the
    /// database waits for `turn`, and what that gives is kept until the picture is there. With `None` nothing is
    /// downloaded.
    pub async fn image_in_turn<T>(
        &self,
        plugin: &PluginId,
        poster: &Poster,
        turn: impl Future<Output = Option<T>>,
    ) -> Result<Vec<u8>, ImageError> {
        let key = PictureKey { plugin, address: &poster.hash() };
        let cached = self.inner.cached_picture(&key).await;

        match (cached, poster) {
            (Some(picture), Poster::Link(url)) => {
                if picture.is_old {
                    self.renew(plugin, url);
                }

                Ok(picture.bytes)
            }
            (Some(picture), Poster::Kept(_)) => Ok(picture.bytes),
            (None, Poster::Link(url)) => {
                let _turn = turn.await.ok_or(ImageError::Unwanted)?;

                self.inner.load_picture(key, url, &self.inner.pictures.of(plugin).missing).await
            }
            (None, Poster::Kept(_)) => Err(ImageError::Lost(plugin.clone())),
        }
    }

    fn renew(&self, plugin: &PluginId, url: &Url) {
        // It is not as if the server had been asked, so the picture stays due.
        if self.inner.picture_access(plugin).is_err() {
            return;
        }

        let (inner, plugin, url) = (Arc::clone(&self.inner), plugin.clone(), url.clone());
        let renewal = async move { inner.renew_picture(&plugin, &url).await };

        self.renewals.begin(renewal, &self.inner.runtime);
    }
}

/// Goes by the first bytes: servers often call a picture something else, or call a page with an error a picture.
fn is_picture(bytes: &[u8]) -> bool {
    let is_webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP".as_slice());

    is_webp || bytes.starts_with(JPEG_START) || bytes.starts_with(PNG_START)
}

#[cfg(test)]
mod tests {
    use std::future::pending;
    use std::time::Duration;

    use cinebox_net::NetConfig;
    use futures_util::future::join_all;
    use httpmock::{Mock, MockServer};
    use tokio::time::{sleep, timeout};

    use super::*;
    use crate::manifest::Language;
    use crate::registry::OldData;
    use crate::test_folder::TestFolder;

    const PATH: &str = "/1.jpg";
    const PICTURE: &[u8] = b"\xFF\xD8\xFF picture";
    const NEW_PICTURE: &[u8] = b"\xFF\xD8\xFF new picture";

    const PLUGIN: &str = "import { definePlugin } from 'cinebox';
                          export default definePlugin({
                              id: 'com.example.tv', name: 'TV', version: '1.0.0', api: 1,
                              settings: { server: { type: 'url', title: 'Server' } },
                              extensions: { sections: { films: { title: 'Films', load: () => ({ items: [] }) } } },
                          });";

    /// A plugin that is installed and does not run, with the server from its settings.
    struct Setup {
        registry: Registry,

        server: MockServer,

        // Only owned. After the registry, which has to be gone before it.
        _folder: TestFolder,
    }

    impl Setup {
        async fn new(test: &str) -> Self {
            // Tests run at once, so each needs a folder of its own.
            let folder = TestFolder::new(&format!("pictures-{test}"));
            let registry = Registry::open(folder.path(), NetConfig::direct(), Language::English).await.unwrap();
            let candidate = registry.look_at_file("index.js".to_owned(), PLUGIN.into()).await.unwrap();
            registry.install(candidate, OldData::Keep).await.unwrap();

            let server = MockServer::start_async().await;
            registry.set_setting(&plugin(), "server", server.base_url().into()).await.unwrap();

            Self { registry, server, _folder: folder }
        }

        async fn serve(&self, status: u16, body: &[u8]) -> Mock<'_> {
            self.server.reset_async().await;

            let mock = self.server.mock_async(|when, then| {
                when.path(PATH);
                then.status(status).body(body);
            });

            mock.await
        }

        /// The server takes every request for a JPEG and gives no answer to it while the test runs.
        async fn hang(&self) {
            self.server.reset_async().await;

            let mock = self.server.mock_async(|when, then| {
                when.path_matches(".*[.]jpg");
                then.status(200).body(NEW_PICTURE).delay(Duration::from_secs(10));
            });

            mock.await;
        }

        async fn serve_all(&self, body: &[u8]) {
            let mock = self.server.mock_async(|when, then| {
                when.path_prefix("/");
                then.status(200).body(body);
            });

            mock.await;
        }

        async fn load_all(&self, posters: &[Poster]) {
            for poster in posters {
                self.registry.image(&plugin(), poster).await.unwrap();
            }
        }

        fn poster_at(&self, path: &str) -> Poster {
            Poster::parse(&self.server.url(path)).unwrap()
        }

        fn poster(&self) -> Poster {
            self.poster_at(PATH)
        }

        async fn image(&self) -> Result<Vec<u8>, ImageError> {
            self.registry.image(&plugin(), &self.poster()).await
        }

        /// Until the pictures that are being renewed are there.
        async fn renewed(&self) {
            let mut renewals = mem::take(&mut *self.registry.renewals.tasks());

            while let Some(ended) = renewals.join_next().await {
                ended.unwrap();
            }
        }
    }

    fn plugin() -> PluginId {
        PluginId::parse("com.example.tv").unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_a_download_waits_for_its_turn() {
        let setup = Setup::new("turn").await;
        let served = setup.serve(200, PICTURE).await;
        let (plugin, poster) = (plugin(), setup.poster());
        let refused = || setup.registry.image_in_turn(&plugin, &poster, ready(None::<()>));

        let not_kept = refused().await;
        assert!(matches!(not_kept, Err(ImageError::Unwanted)), "{not_kept:?}");
        assert_eq!(served.calls_async().await, 0);

        setup.image().await.unwrap();
        assert_eq!(refused().await.unwrap(), PICTURE);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_picture_is_renewed_without_a_turn() {
        let setup = Setup::new("old-turn").await;
        setup.serve(200, PICTURE).await;
        setup.image().await.unwrap();
        setup.registry.inner.store.age_pictures().await;
        setup.serve(200, NEW_PICTURE).await;

        let (plugin, poster) = (plugin(), setup.poster());
        let old = setup.registry.image_in_turn(&plugin, &poster, pending::<Option<()>>()).await;
        setup.renewed().await;

        assert_eq!(old.unwrap(), PICTURE);
        assert_eq!(setup.image().await.unwrap(), NEW_PICTURE);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_picture_is_downloaded_once_and_starts_nothing() {
        let setup = Setup::new("once").await;
        let served = setup.serve(200, PICTURE).await;

        let first = setup.image().await.unwrap();
        let second = setup.image().await.unwrap();

        assert_eq!((first.as_slice(), second.as_slice()), (PICTURE, PICTURE));
        assert_eq!(served.calls_async().await, 1);
        assert_eq!(setup.registry.inner.living.plugins(), []);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_old_picture_is_downloaded_again() {
        let setup = Setup::new("old").await;
        setup.serve(200, PICTURE).await;
        setup.image().await.unwrap();
        setup.serve(200, NEW_PICTURE).await;

        assert_eq!(setup.image().await.unwrap(), PICTURE);

        setup.registry.inner.store.age_pictures().await;

        assert_eq!(setup.image().await.unwrap(), PICTURE, "nobody waits for the newer one");

        setup.renewed().await;

        assert_eq!(setup.image().await.unwrap(), NEW_PICTURE);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_old_picture_is_better_than_none() {
        let setup = Setup::new("old-only").await;
        setup.serve(200, PICTURE).await;
        setup.image().await.unwrap();
        setup.registry.inner.store.age_pictures().await;
        let served = setup.serve(500, b"").await;

        for _ in 0..3 {
            assert_eq!(setup.image().await.unwrap(), PICTURE);

            setup.renewed().await;
        }

        assert_eq!(served.calls_async().await, 1, "a server that has nothing is not asked every time");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_old_picture_does_not_wait_for_a_server_that_hangs() {
        let setup = Setup::new("old-hangs").await;
        setup.serve(200, PICTURE).await;
        setup.image().await.unwrap();
        setup.registry.inner.store.age_pictures().await;
        setup.hang().await;

        let picture = timeout(Duration::from_secs(2), setup.image()).await;

        assert_eq!(picture.unwrap().unwrap(), PICTURE);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_missing_picture_does_not_wait_for_old_ones() {
        let setup = Setup::new("old-first").await;
        let old = (0..MAX_PARALLEL_IMAGES).map(|index| setup.poster_at(&format!("/{index}.jpg")));
        let old: Vec<Poster> = old.collect();
        setup.serve_all(PICTURE).await;
        setup.load_all(&old).await;
        setup.registry.inner.store.age_pictures().await;
        setup.hang().await;
        setup.load_all(&old).await;
        setup.serve_all(NEW_PICTURE).await;

        let missing = setup.poster_at("/missing.png");
        let picture = timeout(Duration::from_secs(2), setup.registry.image(&plugin(), &missing)).await;

        assert_eq!(picture.unwrap().unwrap(), NEW_PICTURE);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_picture_that_is_renewed_does_not_keep_the_folder() {
        let setup = Setup::new("old-closed").await;
        setup.serve(200, PICTURE).await;
        setup.image().await.unwrap();
        setup.registry.inner.store.age_pictures().await;
        setup.hang().await;
        setup.image().await.unwrap();

        setup.registry.close().await;

        assert_eq!(Arc::strong_count(&setup.registry.inner), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_old_picture_of_a_plugin_that_is_off_is_renewed_once_it_is_on() {
        let setup = Setup::new("old-off").await;
        setup.serve(200, PICTURE).await;
        setup.image().await.unwrap();
        setup.registry.inner.store.age_pictures().await;
        let served = setup.serve(200, NEW_PICTURE).await;
        setup.registry.turn_off(&plugin()).await.unwrap();

        assert_eq!(setup.image().await.unwrap(), PICTURE);
        setup.renewed().await;
        assert_eq!(served.calls_async().await, 0);

        setup.registry.turn_on(&plugin()).await.unwrap();
        setup.image().await.unwrap();
        setup.renewed().await;

        assert_eq!(setup.image().await.unwrap(), NEW_PICTURE);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_removed_plugin_leaves_its_pictures() {
        let setup = Setup::new("removed").await;
        setup.serve(200, PICTURE).await;
        setup.image().await.unwrap();

        setup.registry.remove(&plugin()).await.unwrap();

        let kept = setup.registry.image(&plugin(), &setup.poster().outliving()).await;
        assert_eq!(kept.unwrap(), PICTURE);
        assert_eq!(setup.image().await.unwrap(), PICTURE);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_picture_without_its_address_is_given_only_from_the_cache() {
        let setup = Setup::new("lost").await;
        let served = setup.serve(200, PICTURE).await;

        let error = setup.registry.image(&plugin(), &setup.poster().outliving()).await.unwrap_err();

        assert!(matches!(error, ImageError::Lost(_)), "{error}");
        assert_eq!(served.calls_async().await, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn nothing_is_downloaded_for_a_removed_plugin() {
        let setup = Setup::new("removed-missing").await;
        let served = setup.serve(200, PICTURE).await;
        setup.registry.remove(&plugin()).await.unwrap();

        let error = setup.image().await.unwrap_err();

        assert!(matches!(error, ImageError::NotInstalled(_)), "{error}");
        assert_eq!(served.calls_async().await, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_plugin_that_is_off_shows_the_pictures_it_has() {
        let setup = Setup::new("off").await;
        setup.serve(200, PICTURE).await;
        setup.image().await.unwrap();

        setup.registry.turn_off(&plugin()).await.unwrap();

        assert_eq!(setup.image().await.unwrap(), PICTURE);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn nothing_is_downloaded_for_a_plugin_that_is_off() {
        let setup = Setup::new("off-missing").await;
        let served = setup.serve(200, PICTURE).await;
        setup.registry.turn_off(&plugin()).await.unwrap();

        let error = setup.image().await.unwrap_err();

        assert!(matches!(error, ImageError::TurnedOff(_)), "{error}");
        assert_eq!(served.calls_async().await, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_address_out_of_reach_is_refused() {
        let setup = Setup::new("reach").await;
        let neighbour = MockServer::start_async().await;

        let poster = Poster::parse(&neighbour.url("/1.jpg?token=abc")).unwrap();

        let error = setup.registry.image(&plugin(), &poster).await.unwrap_err();

        assert_eq!(error.to_string(), "127.0.0.1 is not in the plugin's `hosts`");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_that_is_no_picture_is_refused_and_not_kept() {
        let setup = Setup::new("no-picture").await;

        setup.serve(200, b"<html>").await;
        let page = setup.image().await.unwrap_err();
        setup.serve(404, PICTURE).await;
        let missing = setup.image().await.unwrap_err();
        setup.serve(200, PICTURE).await;

        assert!(matches!(page, ImageError::NotAPicture), "{page}");
        assert!(matches!(missing, ImageError::Status(404)), "{missing}");
        assert_eq!(setup.image().await.unwrap(), PICTURE);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_picture_too_many_waits_for_the_others() {
        let setup = Setup::new("queue").await;
        let slow = setup.server.mock_async(|when, then| {
            when.path_prefix("/slow");
            then.status(200).body(PICTURE).delay(Duration::from_millis(1_500));
        });

        let slow = slow.await;
        let posters = (0..=MAX_PARALLEL_IMAGES).map(|index| setup.poster_at(&format!("/slow/{index}")));
        let posters: Vec<Poster> = posters.collect();
        let plugin = plugin();
        let images = join_all(posters.iter().map(|poster| setup.registry.image(&plugin, poster)));

        let arrived_at_once = async {
            while slow.calls_async().await < MAX_PARALLEL_IMAGES {
                sleep(Duration::from_millis(5)).await;
            }

            // Enough for one more, if it did not wait.
            sleep(Duration::from_millis(300)).await;

            slow.calls_async().await
        };

        let arrived_at_once = timeout(Duration::from_secs(10), arrived_at_once);
        let (images, arrived_at_once) = futures_util::join!(images, arrived_at_once);

        assert!(images.iter().all(Result::is_ok));
        assert_eq!(arrived_at_once, Ok(MAX_PARALLEL_IMAGES));
    }

    #[test]
    fn pictures_are_known_by_their_first_bytes() {
        for bytes in [b"\xFF\xD8\xFF\xE0".as_slice(), b"\x89PNG\r\n\x1A\n\0", b"RIFF\x10\0\0\0WEBPVP8 "] {
            assert!(is_picture(bytes), "{bytes:?}");
        }

        for bytes in [b"".as_slice(), b"<html>", b"GIF89a", b"\x89PNG", b"RIFF\x10\0\0\0WAVE", b"RIFF"] {
            assert!(!is_picture(bytes), "{bytes:?}");
        }
    }
}
