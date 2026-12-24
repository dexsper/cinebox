//! Watch progress and playback-prefs persistence, off the UI thread.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cinebox_core::{MediaKind, TorrentPlaybackPrefs, WatchHistoryEntry, WatchKey};
use cinebox_plugins::{Position, Progress, ProgressEvent, ReleaseKey};
use tokio::task::JoinHandle;
use tracing::{debug, warn};

use crate::screens::play::{PluginPlay, WatchCard};
use crate::services::watch_saves::{PluginWrite, TitleWrite, WatchWrite};
use crate::services::{Services, jobs};

use super::plugin_events::PluginEvents;
use super::{PlayerPhase, PlayerScreen, PlayerState};

/// How often the progress is saved while a video plays.
const SAVE_INTERVAL: Duration = Duration::from_secs(10);

/// The last time that the progress was saved.
#[derive(Debug, Clone, Copy)]
pub(super) struct SavedProgress {
    at: Instant,

    /// `false` for a video that had no [`Place`] yet, or never has one.
    has_place: bool,
}

/// Where a video can be gone on from, in seconds.
#[derive(Debug, Clone, Copy, Default)]
struct Place {
    time: f64,
    duration: f64,
}

impl Place {
    /// `None` for a live stream. Also for a video of unknown length, which would wipe the place stored before.
    fn of(state: &PlayerState) -> Option<Self> {
        let has_place = !state.is_live() && state.duration > 0.0;

        has_place.then_some(Self { time: state.time, duration: state.duration })
    }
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

/// The key torrents save the same video under. `None` for one that only its plugin can name.
fn shared_key(state: &PlayerState) -> Option<WatchKey> {
    let title = state.card.id().tmdb()?;
    let files = state.files();

    jobs::shared_key(title, files.get(state.file_index())?, files.len())
}

fn place_write(state: &PlayerState, place: Place) -> Option<WatchWrite> {
    let Place { time, duration } = place;

    if let Some(key) = shared_key(state) {
        return Some(WatchWrite::Title(TitleWrite::Place { key, time, duration }));
    }

    let key = state.source.plugin()?.file_key()?;
    let position = Position { time: to_duration(time), duration: to_duration(duration) };

    Some(WatchWrite::Plugin(PluginWrite::Place { key, position }))
}

/// `None` for an episode without numbers, which the history cannot tell from the others.
fn history_write(state: &PlayerState, place: Option<Place>) -> Option<WatchWrite> {
    let (item, section) = match &state.card {
        WatchCard::Tmdb { item, section } => (item, *section),
        // `cinebox.sqlite` never gets a card that only its plugin knows.
        WatchCard::Plugin(card) => return Some(WatchWrite::Plugin(PluginWrite::History(card.as_ref().clone()))),
    };

    let is_film = item.kind == MediaKind::Movie;
    if !is_film && shared_key(state).is_none() {
        return None;
    }

    let file = state.files().get(state.file_index())?;
    let Place { time, duration } = place.unwrap_or_default();
    let entry = WatchHistoryEntry {
        kind: item.kind,
        id: item.id,
        section,
        title: item.title.clone(),
        poster_path: item.poster_path.clone(),
        year: item.year,
        vote: item.vote,
        // A film is looked up without numbers, even when the plugin gave some.
        season: file.season.filter(|_| !is_film),
        episode: file.episode.filter(|_| !is_film),
        episode_title: Some(file.title.clone()),
        time,
        duration,
    };

    let write = match place {
        Some(_) => TitleWrite::History { entry, hash: None },
        None => TitleWrite::HistoryWithoutPlace(entry),
    };

    Some(WatchWrite::Title(write))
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

    fn is_progress_fresh(&self) -> bool {
        let Some(last) = self.last_progress else { return false };

        let is_recent = last.at.elapsed() < SAVE_INTERVAL;
        if last.has_place {
            return is_recent;
        }

        // The length may come after the first picture, and the place is not to wait for the next time then.
        let has_place = matches!(&self.phase, Some(PlayerPhase::Playing(state)) if Place::of(state).is_some());

        is_recent && !has_place
    }

    /// Does not wait for the disk: the handle ends once the progress is there.
    pub(super) fn save_progress(&mut self, svc: &mut Services, force: bool) -> Option<JoinHandle<()>> {
        if !force && self.is_progress_fresh() {
            return None;
        }

        if self.plugin_play().is_some() {
            return self.save_plugin_progress(svc, force);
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
            // Only titles of TMDB have torrents.
            let WatchCard::Tmdb { item, section } = &state.card else { return None };

            let entry = WatchHistoryEntry {
                kind: item.kind,
                id: item.id,
                section: *section,
                title: item.title.clone(),
                poster_path: item.poster_path.clone(),
                year: item.year,
                vote: item.vote,
                season,
                episode,
                episode_title: Some(episode_title),
                time,
                duration,
            };

            state.source.set_current_timecode(time);

            (entry, hash, time, duration, state.card.clone(), file_id)
        };

        let key = WatchKey { kind: entry.kind, id: entry.id, season: entry.season, episode: entry.episode };
        let track = svc.settings.torrserver.is_tracking_position();

        let place = TitleWrite::Place { key, time, duration };
        let history = TitleWrite::History { entry, hash: Some(hash.clone()) };
        // What goes to `/viewed` below is this device's own, so the sync must not take it back in.
        let sent = track.then(|| TitleWrite::SentPlace { hash: hash.clone(), file_id, time });
        let writes = [Some(place), Some(history), sent].into_iter().flatten();
        let db_job = svc.save_watched(writes.map(WatchWrite::Title));

        svc.mark_watched(card.id());
        svc.mark_watching_if_unset(&card);
        self.last_progress = Some(SavedProgress { at: Instant::now(), has_place: true });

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

    /// Any video that has played gets into the history. One with a place to go on from also has the place saved, and is
    /// being watched from then on.
    fn save_plugin_progress(&mut self, svc: &mut Services, force: bool) -> Option<JoinHandle<()>> {
        // The lists keep the section that a title came with, so a guess waits for the details as long as it can.
        let is_card_known = force || self.details.is_none();

        let Some(PlayerPhase::Playing(state)) = &mut self.phase else { return None };

        let place = Place::of(state);
        let has_played = place.is_some() || state.has_run;

        if state.error.is_some() || !has_played {
            return None;
        }

        let place_write = place.and_then(|place| place_write(state, place));
        let writes = [place_write, history_write(state, place)];
        let db_job = svc.save_watched(writes.into_iter().flatten());

        // After a restart a title of TMDB without a place has no badge either, see `Store::watched_keys`.
        if place.is_some() || matches!(state.card, WatchCard::Plugin(_)) {
            svc.mark_watched(state.card.id());
        }

        self.last_progress = Some(SavedProgress { at: Instant::now(), has_place: place.is_some() });

        if place.is_none() {
            return db_job;
        }

        state.source.set_current_timecode(state.time);

        if is_card_known {
            svc.mark_watching_if_unset(&state.card);
        }

        self.tell_plugin(svc, ProgressEvent::Position);

        db_job
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use cinebox_core::WatchKey;

    use super::super::preparing::tests::{plugin_spec, stream};
    use super::super::tests::{spec, youtube_spec};
    use super::super::{LoadSpec, PlayerPhase, PlayerScreen, PlayerState};
    use crate::app::nav::MediaRef;
    use crate::screens::play::WatchCard;
    use crate::services::plugins::tests::TestPlugin;
    use crate::services::watch_saves::{PluginWrite, WatchSaves, WatchWrite};
    use crate::services::{Services, db_block_on};
    use crate::title::{TitleId, plugin_card, plugin_title};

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
        assert!(svc.is_watched(&TitleId::Tmdb { kind, id }));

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

        let MediaRef { kind, id } = episode.card.id().tmdb().unwrap();
        let key = WatchKey { kind, id, season: Some(1), episode: Some(2) };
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

        assert!(svc.is_watched(episode.card.id()));

        Ok(())
    }

    fn film_in_parts() -> LoadSpec {
        LoadSpec { card: youtube_spec().card, ..plugin_spec() }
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

        let MediaRef { kind, id } = film.card.id().tmdb().unwrap();
        let key = WatchKey { kind, id, season: None, episode: None };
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

        let MediaRef { kind, id } = film.card.id().tmdb().unwrap();
        let key = WatchKey { kind, id, season: None, episode: None };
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

    fn plugin_card_spec() -> LoadSpec {
        LoadSpec { card: WatchCard::Plugin(Box::new(plugin_card("ch-101"))), ..plugin_spec() }
    }

    #[test]
    fn a_card_of_a_plugin_stays_out_of_the_shared_history() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let mut screen = playing(&plugin_card_spec());

        let job = screen.save_progress(&mut svc, true);

        // Without open plugins there is nowhere else to write.
        assert!(job.is_none());
        assert_eq!(db_block_on(db.recently_watched(10, None))?, Vec::new());
        assert_eq!(db_block_on(db.library_entries())?, Vec::new());

        Ok(())
    }

    #[test]
    fn a_card_of_a_plugin_is_marked_watched() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        let mut screen = playing(&plugin_card_spec());

        screen.save_progress(&mut svc, true);

        assert!(svc.is_watched(&plugin_title("ch-101")));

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
        assert!(!svc.is_watched(live.card.id()));

        Ok(())
    }

    #[test]
    fn a_watched_card_of_a_plugin_is_kept_by_the_plugins() -> Result<(), cinebox_core::StoreError> {
        let mut installed = TestPlugin::new("watched-card");
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        std::mem::swap(&mut svc.plugins, &mut installed.plugins);
        let mut screen = playing(&plugin_card_spec());

        let job = screen.save_progress(&mut svc, true).unwrap();
        db_block_on(job).unwrap();

        let registry = Arc::clone(svc.plugins.registry().unwrap());
        std::mem::swap(&mut svc.plugins, &mut installed.plugins);
        let watched = db_block_on(registry.watched_cards(10)).unwrap();
        let cards: Vec<_> = watched.into_iter().map(|watched| watched.card).collect();
        assert_eq!(cards, vec![plugin_card("ch-101").to_card()]);
        assert_eq!(db_block_on(db.recently_watched(10, None))?, Vec::new());

        Ok(())
    }

    #[test]
    fn the_history_of_a_title_is_on_the_disk_when_the_app_exits() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let mut screen = playing(&spec(1, 3));
        screen.save_progress(&mut svc, true);

        svc.close();

        assert_eq!(db_block_on(db.recently_watched(10, None))?.len(), 1);

        Ok(())
    }

    #[test]
    fn the_history_of_a_card_is_on_the_disk_when_the_app_exits() -> Result<(), cinebox_core::StoreError> {
        let mut installed = TestPlugin::new("watched-at-exit");
        let registry = Arc::clone(installed.registry());
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        std::mem::swap(&mut svc.plugins, &mut installed.plugins);
        // One alone could be there in time by chance.
        for number in 0..20 {
            let card = WatchCard::Plugin(Box::new(plugin_card(&number.to_string())));
            let mut screen = playing(&LoadSpec { card, ..plugin_spec() });
            screen.save_progress(&mut svc, true);
        }

        svc.close();

        let watched = db_block_on(registry.watched_cards(100)).unwrap();
        std::mem::swap(&mut svc.plugins, &mut installed.plugins);
        assert_eq!(watched.len(), 20);

        Ok(())
    }

    fn film_in_one_file() -> LoadSpec {
        let mut film = film_in_parts();
        let play = film.source.plugin_mut().unwrap();
        play.files.truncate(1);
        play.file_index = 0;

        film
    }

    fn live(spec: LoadSpec) -> PlayerScreen {
        let mut live = spec;
        let play = live.source.plugin_mut().unwrap();
        play.stream = Some(cinebox_plugins::Stream { is_live: true, ..stream() });

        playing(&live)
    }

    fn run(screen: &mut PlayerScreen) -> &mut PlayerState {
        let Some(PlayerPhase::Playing(state)) = &mut screen.phase else { panic!("nothing plays") };
        state.has_run = true;

        state
    }

    #[test]
    fn a_live_stream_that_ran_is_in_the_history_and_has_no_place() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let mut screen = live(film_in_one_file());
        run(&mut screen);

        let job = screen.save_progress(&mut svc, true).unwrap();
        db_block_on(job).unwrap();

        let title = TitleId::from(youtube_spec().card.id());
        let MediaRef { kind, id } = youtube_spec().card.id().tmdb().unwrap();
        let key = WatchKey { kind, id, season: None, episode: None };
        assert_eq!(db_block_on(db.recently_watched(10, None))?.len(), 1);
        assert_eq!(db_block_on(db.get_watch_timeline(key))?, None);
        assert!(!svc.is_watched(&title));
        assert_eq!(svc.library_mark(&title).status, None);

        Ok(())
    }

    #[test]
    fn a_live_stream_that_failed_saves_nothing() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        let mut screen = live(film_in_one_file());
        run(&mut screen).error = Some(String::from("broken"));

        let job = screen.save_progress(&mut svc, true);

        assert!(job.is_none());
        assert!(!svc.is_watched(youtube_spec().card.id()));

        Ok(())
    }

    #[test]
    fn a_place_is_saved_as_soon_as_the_length_is_known() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        let mut screen = playing(&plugin_spec());
        run(&mut screen).duration = 0.0;
        let without_length = screen.save_progress(&mut svc, false);
        let too_soon = screen.save_progress(&mut svc, false);

        run(&mut screen).duration = 2400.0;
        let with_length = screen.save_progress(&mut svc, false);
        let again = screen.save_progress(&mut svc, false);

        assert!(without_length.is_some());
        assert!(too_soon.is_none());
        assert!(with_length.is_some());
        assert!(again.is_none());

        Ok(())
    }

    #[test]
    fn a_film_watched_before_keeps_its_badge_after_a_live_stream_of_it() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let film = playing(&film_in_one_file()).save_progress(&mut svc, true).unwrap();
        db_block_on(film).unwrap();
        let before = db_block_on(db.watched_keys())?;
        assert_eq!(before.len(), 1);
        let mut channel = live(film_in_one_file());
        run(&mut channel);

        db_block_on(channel.save_progress(&mut svc, true).unwrap()).unwrap();

        assert_eq!(db_block_on(db.watched_keys())?, before);

        Ok(())
    }

    #[test]
    fn a_film_watched_before_keeps_its_badge_after_a_video_without_a_length() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let film = playing(&film_in_one_file()).save_progress(&mut svc, true).unwrap();
        db_block_on(film).unwrap();
        let mut endless = playing(&film_in_one_file());
        run(&mut endless).duration = 0.0;

        db_block_on(endless.save_progress(&mut svc, true).unwrap()).unwrap();

        assert_eq!(db_block_on(db.watched_keys())?.len(), 1);

        Ok(())
    }

    #[test]
    fn a_title_watched_live_has_no_badge_now_or_after_a_restart() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(Arc::clone(&db));
        let mut channel = live(film_in_one_file());
        run(&mut channel);

        db_block_on(channel.save_progress(&mut svc, true).unwrap()).unwrap();

        assert!(!svc.is_watched(youtube_spec().card.id()));
        assert_eq!(db_block_on(db.watched_keys())?, []);
        assert_eq!(db_block_on(db.recently_watched(10, None))?.len(), 1);
        assert!(svc.take_home_refresh(), "Home shows it");

        Ok(())
    }

    #[test]
    fn the_progress_of_a_torrent_does_not_wait_for_the_plugins() -> Result<(), cinebox_core::StoreError> {
        let db = Arc::new(db_block_on(cinebox_core::Store::memory())?);
        let mut svc = Services::test_with_db(db);
        svc.watch_saves = WatchSaves::stuck_at(WatchWrite::Plugin(PluginWrite::History(plugin_card("news"))));

        let saved = playing(&spec(1, 3)).save_progress(&mut svc, true).unwrap();
        let end = db_block_on(async { tokio::time::timeout(Duration::from_secs(2), saved).await });

        assert!(end.is_ok(), "the tags on the page of the torrents wait for this");

        Ok(())
    }
}
