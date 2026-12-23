//! Watch progress and playback-prefs persistence, off the UI thread.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cinebox_core::{MediaKind, Store, TorrentPlaybackPrefs, WatchHistoryEntry, WatchKey};
use cinebox_plugins::{FileKey, Position, Progress, ProgressEvent, Registry, ReleaseKey};
use tracing::{debug, warn};

use crate::app::nav::MediaRef;
use crate::screens::play::PluginPlay;
use crate::services::Services;
use crate::services::jobs;

use super::plugin_events::PluginEvents;
use super::{PlayerPhase, PlayerScreen, PlayerState};

/// Where a file of a plugin was left, on its way to the disk.
struct PositionWrite {
    place: Option<PlaceWrite>,

    /// `None` for an episode without numbers, which the history cannot tell from the others.
    history: Option<HistoryWrite>,
}

enum PlaceWrite {
    /// In the timeline that torrents share.
    Shared { db: Arc<Store>, key: WatchKey, time: f64, duration: f64 },

    /// Apart from it, for a file that only its plugin can name.
    Own { registry: Arc<Registry>, key: FileKey, position: Position },
}

struct HistoryWrite {
    db: Arc<Store>,
    entry: WatchHistoryEntry,
}

// Zero for a negative or non-finite number.
fn to_duration(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}

fn save_plugin_prefs(svc: &Services, key: ReleaseKey, prefs: TorrentPlaybackPrefs) {
    let Some(registry) = svc.plugins.registry() else { return };

    let json = match serde_json::to_string(&prefs) {
        Ok(json) => json,
        Err(error) => {
            warn!(%error, "failed to serialize playback prefs");
            return;
        }
    };

    let registry = Arc::clone(registry);
    egui_async::bind::ASYNC_RUNTIME.spawn(async move {
        if let Err(error) = registry.set_playback_prefs(&key, &json).await {
            warn!(%error, "failed to save the playback prefs of a plugin's release");
        }
    });
}

impl PlaceWrite {
    fn new(svc: &Services, state: &PlayerState, shared: Option<WatchKey>) -> Option<Self> {
        let Some(key) = shared else { return Self::own(svc, state) };

        Some(Self::Shared { db: svc.db.clone()?, key, time: state.time, duration: state.duration })
    }

    fn own(svc: &Services, state: &PlayerState) -> Option<Self> {
        let registry = Arc::clone(svc.plugins.registry()?);
        let key = state.source.plugin()?.file_key()?;
        let position = Position { time: to_duration(state.time), duration: to_duration(state.duration) };

        Some(Self::Own { registry, key, position })
    }

    async fn run(self) {
        match self {
            Self::Shared { db, key, time, duration } => {
                if let Err(error) = db.upsert_watch_timeline(key, time, duration).await {
                    warn!(%error, "failed to save watch timeline");
                }
            }
            Self::Own { registry, key, position } => {
                if let Err(error) = registry.set_position(&key, position).await {
                    warn!(%error, "failed to save the position of a plugin's file");
                }
            }
        }
    }
}

impl HistoryWrite {
    fn new(svc: &Services, state: &PlayerState) -> Option<Self> {
        let db = svc.db.clone()?;
        let file = state.files().get(state.file_index())?;
        let is_film = state.card.kind == MediaKind::Movie;
        let entry = WatchHistoryEntry {
            kind: state.card.kind,
            id: state.card.id,
            section: state.card.section,
            title: state.card.title.clone(),
            poster_path: state.card.poster_path.clone(),
            year: state.card.year,
            vote: state.card.vote,
            // A film is looked up without numbers, even when the plugin gave some.
            season: file.season.filter(|_| !is_film),
            episode: file.episode.filter(|_| !is_film),
            episode_title: Some(file.title.clone()),
            time: state.time,
            duration: state.duration,
        };

        Some(Self { db, entry })
    }

    async fn run(self) {
        if let Err(error) = self.db.upsert_watch_history(&self.entry, None).await {
            warn!(%error, "failed to save watch history");
        }
    }
}

impl PositionWrite {
    fn new(svc: &Services, state: &PlayerState) -> Option<Self> {
        let files = state.files();
        let file = files.get(state.file_index())?;
        let title = MediaRef { kind: state.card.kind, id: state.card.id };
        let shared = jobs::shared_key(title, file, files.len());

        let is_listed = shared.is_some() || title.kind == MediaKind::Movie;
        let history = if is_listed { HistoryWrite::new(svc, state) } else { None };
        let place = PlaceWrite::new(svc, state, shared);
        let has_work = place.is_some() || history.is_some();

        has_work.then_some(Self { place, history })
    }

    async fn run(self) {
        if let Some(place) = self.place {
            place.run().await;
        }

        if let Some(history) = self.history {
            history.run().await;
        }
    }
}

impl PlayerScreen {
    pub(super) fn save_prefs(&self, svc: &Services) {
        if let Some(play) = self.plugin_play() {
            save_plugin_prefs(svc, play.release_key(), self.prefs);
            return;
        }

        let Some(db) = svc.db.clone() else {
            return;
        };

        let hash = match &self.phase {
            Some(PlayerPhase::Playing(state)) => {
                let Some(hash) = state.torrent_hash() else {
                    return;
                };

                hash.to_owned()
            }
            Some(PlayerPhase::Buffering(state)) => state.hash.clone(),
            Some(PlayerPhase::Preparing(_)) | None => return,
        };

        let prefs = self.prefs;
        egui_async::bind::ASYNC_RUNTIME.spawn(async move {
            if let Err(error) = db.put_torrent_prefs(&hash, &prefs).await {
                warn!(%error, "failed to save torrent playback prefs");
            }
        });
    }

    /// Persists progress off the UI thread; the returned handle is only
    /// awaited by tests.
    pub(super) fn save_progress(&mut self, svc: &mut Services, force: bool) -> Option<tokio::task::JoinHandle<()>> {
        if !force {
            let recent = self.progress_saved_at.is_some_and(|at| at.elapsed() < Duration::from_secs(10));

            if recent {
                return None;
            }
        }

        if self.plugin_play().is_some() {
            return self.save_plugin_progress(svc);
        }

        let (entry, hash, time, duration, card, file_id) = {
            let Some(PlayerPhase::Playing(state)) = &mut self.phase else {
                return None;
            };

            if state.error.is_some() {
                return None;
            }

            if state.is_youtube() {
                return None;
            }

            let file_index = state.file_index();
            let file = state.files().get(file_index)?;
            let season = file.season;
            let episode = file.episode;
            let episode_title = file.title.clone();
            let file_id = file.id;
            let hash = state.torrent_hash()?.to_owned();
            let time = state.time;
            let duration = state.duration;
            let kind = state.card.kind;
            let id = state.card.id;
            let entry = WatchHistoryEntry {
                kind,
                id,
                section: state.card.section,
                title: state.card.title.clone(),
                poster_path: state.card.poster_path.clone(),
                year: state.card.year,
                vote: state.card.vote,
                season,
                episode,
                episode_title: Some(episode_title),
                time,
                duration,
            };

            state.source.set_current_timecode(time);

            (entry, hash, time, duration, state.card.clone(), file_id)
        };

        let key = WatchKey { kind: card.kind, id: card.id, season: entry.season, episode: entry.episode };
        let track = svc.settings.torrserver.is_tracking_position();

        let db_job = svc.db.clone().map(|db| {
            let history_hash = hash.clone();

            egui_async::bind::ASYNC_RUNTIME.spawn(async move {
                let timeline = db.upsert_watch_timeline(key, time, duration);

                if let Err(error) = timeline.await {
                    warn!(%error, "failed to save watch timeline");
                }

                if let Err(error) = db.upsert_watch_history(&entry, Some(&history_hash)).await {
                    warn!(%error, "failed to save watch history");
                }

                // What goes to `/viewed` below is this device's own, so the sync must not take it back in.
                if !track {
                    return;
                }

                if let Err(error) = db.put_viewed_seen(&history_hash, file_id, time).await {
                    warn!(%error, "failed to record the sent server position");
                }
            })
        });

        svc.mark_watched(key.kind, key.id);
        svc.mark_watching_if_unset(&card);
        self.progress_saved_at = Some(Instant::now());

        if !track {
            return db_job;
        }

        let torr = jobs::TorrCtx::from(&svc.settings);
        self.viewed_job.request(async move {
            cinebox_torrserver::viewed_set(&torr.server, &hash, file_id, time).await.map_err(jobs::JobError::from)
        });

        db_job
    }

    /// Tells the plugin whose file plays where playback is, without waiting for it.
    pub(super) fn tell_plugin(&mut self, svc: &Services, event: ProgressEvent) {
        let Some(PlayerPhase::Playing(state)) = &self.phase else { return };

        let Some(play) = state.source.plugin() else { return };

        let Some(registry) = svc.plugins.registry() else { return };

        let Some(file) = play.handle().cloned() else { return };

        let registry = Arc::clone(registry);
        let source = play.source.clone();
        let progress = Progress { event, position: to_duration(state.time), duration: to_duration(state.duration) };
        let events = self.plugin_events.get_or_insert_with(PluginEvents::new);

        events.push(event, async move {
            if let Err(error) = registry.tell_progress(&source, &file, progress).await {
                debug!(plugin = %source.plugin, %error, "failed to tell the plugin the progress");
            }
        });
    }

    fn plugin_play(&self) -> Option<&PluginPlay> {
        match self.phase.as_ref()? {
            PlayerPhase::Playing(state) => state.source.plugin(),
            PlayerPhase::Preparing(preparing) => Some(&preparing.play),
            PlayerPhase::Buffering(_) => None,
        }
    }

    fn save_plugin_progress(&mut self, svc: &mut Services) -> Option<tokio::task::JoinHandle<()>> {
        let Some(PlayerPhase::Playing(state)) = &mut self.phase else { return None };

        // A live stream has no place to keep, and one without a duration would wipe the stored one.
        if state.error.is_some() || state.source.is_live() || state.duration <= 0.0 {
            return None;
        }

        state.source.set_current_timecode(state.time);

        let write = PositionWrite::new(svc, state);
        svc.mark_watched(state.card.kind, state.card.id);
        svc.mark_watching_if_unset(&state.card);
        self.progress_saved_at = Some(Instant::now());
        self.tell_plugin(svc, ProgressEvent::Position);

        Some(egui_async::bind::ASYNC_RUNTIME.spawn(write?.run()))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cinebox_core::WatchKey;

    use super::super::preparing::tests::{plugin_spec, stream};
    use super::super::tests::{spec, youtube_spec};
    use super::super::{LoadSpec, PlayerPhase, PlayerScreen, PlayerState};
    use crate::services::{Services, db_block_on};

    #[test]
    fn save_progress_upserts_by_media_id() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db.clone());
        let mut screen = PlayerScreen {
            phase: Some(PlayerPhase::Playing(PlayerState::from_spec(&spec(1, 3)))),
            ..PlayerScreen::default()
        };

        if let Some(PlayerPhase::Playing(state)) = &mut screen.phase {
            state.time = 42.0;
            state.duration = 2400.0;
        }

        let db_job = screen.save_progress(&mut svc, true);
        if let Some(job) = db_job {
            assert!(db_block_on(job).is_ok());
        }

        let kind = cinebox_core::MediaKind::Tv;
        let id = cinebox_core::TmdbId::new(1);
        let key = WatchKey { kind, id, season: Some(1), episode: Some(2) };
        let got = db_block_on(db.get_watch_timeline(key))?;

        assert_eq!(got, Some((42.0, 2400.0)));

        let recent = db_block_on(db.recently_watched(10, None))?;
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].id, id);
        assert_eq!(recent[0].title, "Show");
        assert!(svc.is_watched(kind, id));

        Ok(())
    }

    #[test]
    fn save_progress_marks_the_sent_position_seen() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db.clone());
        svc.settings.torrserver.url = String::new();
        svc.settings.torrserver.sync_history = true;
        let mut screen = PlayerScreen {
            phase: Some(PlayerPhase::Playing(PlayerState::from_spec(&spec(1, 3)))),
            ..PlayerScreen::default()
        };

        if let Some(PlayerPhase::Playing(state)) = &mut screen.phase {
            state.time = 42.0;
        }

        if let Some(job) = screen.save_progress(&mut svc, true) {
            assert!(db_block_on(job).is_ok());
        }

        let seen = db_block_on(db.viewed_seen("deadbeef"))?;
        assert_eq!(seen.len(), 1);
        assert!((seen[0].1 - 42.0).abs() < f64::EPSILON);

        Ok(())
    }

    #[test]
    fn save_progress_skips_youtube() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        let mut screen = PlayerScreen {
            phase: Some(PlayerPhase::Playing(PlayerState::from_spec(&youtube_spec()))),
            ..PlayerScreen::default()
        };

        if let Some(PlayerPhase::Playing(state)) = &mut screen.phase {
            state.time = 12.0;
            state.duration = 90.0;
        }

        assert!(screen.save_progress(&mut svc, true).is_none());

        Ok(())
    }

    fn playing(spec: &LoadSpec) -> PlayerScreen {
        let mut state = PlayerState::from_spec(spec);
        state.time = 42.0;
        state.duration = 2400.0;

        PlayerScreen { phase: Some(PlayerPhase::Playing(state)), ..PlayerScreen::default() }
    }

    fn unnumbered_spec() -> LoadSpec {
        let mut unnumbered = plugin_spec();

        for file in &mut unnumbered.source.plugin_mut().unwrap().files {
            file.season = None;
            file.episode = None;
        }

        unnumbered
    }

    #[test]
    fn a_numbered_episode_of_a_plugin_goes_to_the_shared_history() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let episode = plugin_spec();
        let mut screen = playing(&episode);

        let job = screen.save_progress(&mut svc, true).unwrap();
        db_block_on(job).unwrap();

        let key = WatchKey { kind: episode.card.kind, id: episode.card.id, season: Some(1), episode: Some(2) };
        let timeline = db_block_on(db.get_watch_timeline(key))?;
        assert_eq!(timeline, Some((42.0, 2400.0)));

        Ok(())
    }

    #[test]
    fn a_plugin_episode_is_listed_as_recently_watched() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let mut screen = playing(&plugin_spec());

        let job = screen.save_progress(&mut svc, true).unwrap();
        db_block_on(job).unwrap();

        let recent = db_block_on(db.recently_watched(10, None))?;
        assert_eq!(recent.len(), 1);

        Ok(())
    }

    #[test]
    fn a_plugin_episode_marks_its_title_watched() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        let episode = plugin_spec();
        let mut screen = playing(&episode);

        screen.save_progress(&mut svc, true);

        assert!(svc.is_watched(episode.card.kind, episode.card.id));

        Ok(())
    }

    fn film_in_parts() -> LoadSpec {
        let mut film = plugin_spec();
        film.card.kind = cinebox_core::MediaKind::Movie;

        film
    }

    #[test]
    fn a_film_of_a_plugin_is_kept_without_numbers() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let mut film = film_in_parts();
        let play = film.source.plugin_mut().unwrap();
        play.files.truncate(1);
        play.file_index = 0;
        let mut screen = playing(&film);

        let job = screen.save_progress(&mut svc, true).unwrap();
        db_block_on(job).unwrap();

        let key = WatchKey { kind: film.card.kind, id: film.card.id, season: None, episode: None };
        let timeline = db_block_on(db.get_watch_timeline(key))?;
        assert_eq!(timeline, Some((42.0, 2400.0)));

        Ok(())
    }

    #[test]
    fn a_film_in_parts_is_listed_without_a_shared_position() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let film = film_in_parts();
        let mut screen = playing(&film);

        let job = screen.save_progress(&mut svc, true).unwrap();
        db_block_on(job).unwrap();

        let key = WatchKey { kind: film.card.kind, id: film.card.id, season: None, episode: None };
        assert_eq!(db_block_on(db.get_watch_timeline(key))?, None);
        assert_eq!(db_block_on(db.recently_watched(10, None))?.len(), 1);

        Ok(())
    }

    #[test]
    fn an_episode_without_numbers_stays_out_of_the_shared_history() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let mut screen = playing(&unnumbered_spec());

        let job = screen.save_progress(&mut svc, true);

        // Without open plugins there is nowhere else to write.
        assert!(job.is_none());
        let recent = db_block_on(db.recently_watched(10, None))?;
        assert_eq!(recent, Vec::new());

        Ok(())
    }

    #[test]
    fn a_saved_position_moves_the_timecode_of_a_plugin_file() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        let mut screen = playing(&unnumbered_spec());

        screen.save_progress(&mut svc, true);

        let play = screen.plugin_play().unwrap();
        assert!((play.files[1].timecode - 42.0).abs() < f64::EPSILON);

        Ok(())
    }

    #[test]
    fn a_plugin_file_sends_nothing_to_torrserver() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        svc.settings.torrserver.sync_history = true;
        let mut screen = playing(&plugin_spec());

        screen.save_progress(&mut svc, true);

        assert!(screen.viewed_job.is_idle());

        Ok(())
    }

    #[test]
    fn a_live_stream_saves_nothing() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        let mut live = plugin_spec();
        let play = live.source.plugin_mut().unwrap();
        play.stream = Some(cinebox_plugins::Stream { is_live: true, ..stream() });
        let mut screen = playing(&live);

        let job = screen.save_progress(&mut svc, true);

        assert!(job.is_none());
        assert!(!svc.is_watched(live.card.kind, live.card.id));

        Ok(())
    }
}
