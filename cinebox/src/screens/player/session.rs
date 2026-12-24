//! The player as the OS media session sees it.

use std::error::Error;
use std::sync::Arc;

use cinebox_core::normalize_tmdb_path;
use egui_async::Bind;
use tracing::warn;

use super::PlayerState;
use crate::platform::{self, MediaSessionState, SessionPublisher};
use crate::screens::play::WatchCard;
use crate::services::images::PictureError;
use crate::services::{Services, db_block_on};
use crate::title::{PosterRef, TitleId, TitleRef};

#[derive(Default)]
pub(super) struct MediaSession {
    publisher: SessionPublisher,
    artwork: Option<Artwork>,
}

struct Artwork {
    title: TitleId,
    picture: Picture,
}

enum Picture {
    Ready(Option<Arc<[u8]>>),
    Loading(Bind<Arc<[u8]>, PictureError>),
}

impl MediaSession {
    pub(super) fn publish(&mut self, svc: &Services, state: &PlayerState, ctx: &egui::Context) {
        let artwork = self.artwork_for(svc, &state.card);
        let subtitle = (state.card.title() != state.title).then(|| state.card.title().to_owned());
        // Without a length the OS shows no seek bar.
        let duration = if state.source.is_live() { 0.0 } else { state.duration };
        let session = MediaSessionState {
            title: state.title.clone(),
            subtitle,
            duration,
            artwork,
            playing: !state.is_paused,
            position: state.time,
            can_next: state.has_next(),
            can_previous: state.file_index() > 0,
        };

        let now = ctx.input(|i| i.time);
        let device = platform::device(ctx);
        self.publisher.publish(device.as_ref(), session, now);
    }

    pub(super) fn clear(&mut self, ctx: &egui::Context) {
        let device = platform::device(ctx);
        self.publisher.clear(device.as_ref());
    }

    /// The picture is looked for again: the same title may have another poster now.
    pub(super) fn forget_artwork(&mut self) {
        self.artwork = None;
    }

    fn artwork_for(&mut self, svc: &Services, card: &WatchCard) -> Option<Arc<[u8]>> {
        let title = card.id();
        let shown = self.artwork.take().filter(|artwork| TitleRef::from(&artwork.title) == title);
        let new = || Artwork { title: TitleId::from(title), picture: Picture::of(svc, card) };

        self.artwork.insert(shown.unwrap_or_else(new)).picture.image()
    }
}

impl Picture {
    fn of(svc: &Services, card: &WatchCard) -> Self {
        let (plugin, poster) = match card.poster() {
            None => return Self::Ready(None),
            Some(PosterRef::Tmdb(path)) => return Self::Ready(cached_poster(svc, path)),
            Some(PosterRef::Plugin { plugin, poster }) => (plugin, poster),
        };

        let Some(artwork) = svc.images.artwork(plugin, poster) else { return Self::Ready(None) };

        let mut loading = Bind::new(true);
        loading.request(artwork);

        Self::Loading(loading)
    }

    /// `None` while it loads and when there is none.
    fn image(&mut self) -> Option<Arc<[u8]>> {
        let loading = match self {
            Self::Ready(image) => return image.clone(),
            Self::Loading(loading) => loading,
        };

        let image = loading.take()?.inspect_err(|error| {
            let error: &dyn Error = error;
            warn!(error, "no poster of a plugin's card for the media session");
        });

        let image = image.ok();
        *self = Self::Ready(image.clone());

        image
    }
}

/// Only what the image store already holds (the media page showed the poster):
/// TMDB may be reachable only through the app's own proxy settings, so the OS
/// is never handed a URL to fetch.
fn cached_poster(svc: &Services, path: &str) -> Option<Arc<[u8]>> {
    let path = normalize_tmdb_path(Some(path))?;
    let db = svc.db.as_ref()?;
    let size = svc.settings.tmdb.poster_size.tmdb_path();
    let bytes = db_block_on(db.get_image(size, &path)).ok().flatten()?;

    Some(Arc::from(bytes))
}
