//! Titles, releases and files that the sources of plugins have.

use std::collections::HashMap;
use std::sync::Arc;

use cinebox_core::{MediaDetails, MediaKind, Store, TorrentPlaybackPrefs, WatchKey};
use cinebox_plugins::{
    FoundTitle, Position, Registry, Release, ReleaseKey, Season, SourceFile, SourceId, Stream, StreamReason, Title,
};
use tracing::warn;

use super::JobError;
use crate::app::nav::MediaRef;
use crate::screens::files::{ReadyFiles, TorrentFileRow};
use crate::services::watch_saves::WatchSaves;
use crate::title::{PluginCard, TitleId, TitleRef, card_key};

// More than any series has, so that a wrong answer of TMDB cannot fill the memory.
const MAX_SEASONS: u32 = 1_000;

/// A release to list the files of, and the title it belongs to.
#[derive(Debug)]
pub(crate) struct OpenRelease {
    pub registry: Arc<Registry>,
    pub source: SourceId,
    pub release: Release,
    pub title: TitleId,
    pub runtime_minutes: Option<u32>,
    pub db: Option<Arc<Store>>,
}

#[derive(Debug, Clone)]
pub(crate) struct ReleaseFiles {
    pub rows: ReadyFiles,

    /// What the plugin gets back to play a file: one per row, in the same order.
    pub handles: Arc<[SourceFile]>,
}

/// The only file of a title, whose place was never read because no release was opened.
#[derive(Debug)]
pub(crate) struct PlaceQuery {
    pub registry: Arc<Registry>,
    pub source: SourceId,
    pub title: TitleId,
    pub file: TorrentFileRow,
    pub db: Option<Arc<Store>>,

    /// What was watched last may be the same title.
    pub history: WatchSaves,
}

/// Where the files of one release were left.
struct Places<'a> {
    title: TitleRef<'a>,

    /// The database that torrents share.
    db: Option<&'a Store>,

    /// By the id of the file.
    own: HashMap<String, Position>,

    file_count: usize,
}

/// A file to ask the link of. `reason` says why the last link is not enough.
#[derive(Debug)]
pub(crate) struct StreamCall {
    pub registry: Arc<Registry>,
    pub source: SourceId,
    pub file: SourceFile,
    pub reason: Option<StreamReason>,
}

/// Plugins tell a series from a film by `seasons`, so a series has them even when their number is unknown.
#[must_use]
pub(crate) fn source_title(details: &MediaDetails) -> Title {
    let season_count = details.number_of_seasons.unwrap_or(0).min(MAX_SEASONS);
    let seasons = (1..=season_count).map(|number| Season { number });

    Title {
        id: None,
        tmdb_id: Some(details.id.get()),
        imdb_id: details.imdb_id.clone(),
        title: details.title.clone(),
        original_title: details.original_title.clone(),
        year: details.year,
        seasons: (details.kind == MediaKind::Tv).then(|| seasons.collect()),
    }
}

/// A card goes to its own plugin, which knows it by its id. Nobody can tell whether it is a series.
#[must_use]
pub(crate) fn card_title(card: &PluginCard) -> Title {
    Title {
        id: Some(card.item.clone()),
        tmdb_id: None,
        imdb_id: None,
        title: card.title.clone(),
        original_title: None,
        year: None,
        seasons: None,
    }
}

pub(crate) async fn find_in_source(
    registry: Arc<Registry>,
    source: SourceId,
    title: Title,
) -> Result<Option<FoundTitle>, JobError> {
    Ok(registry.find_title(&source, &title).await?)
}

pub(crate) async fn load_releases(
    registry: Arc<Registry>,
    source: SourceId,
    found: FoundTitle,
) -> Result<Vec<Release>, JobError> {
    Ok(registry.releases(&source, &found).await?)
}

/// Both steps at once, for a title that the source was not asked about yet. `None` when it does not have the title.
pub(crate) async fn find_releases(
    registry: Arc<Registry>,
    source: SourceId,
    title: Title,
) -> Result<Option<Vec<Release>>, JobError> {
    let Some(found) = registry.find_title(&source, &title).await? else { return Ok(None) };

    Ok(Some(registry.releases(&source, &found).await?))
}

/// The key torrents save the same film or episode under. `None` for a file that only its plugin can name, such as
/// one of the `file_count` files of a film.
#[must_use]
pub(crate) fn shared_key(title: MediaRef, row: &TorrentFileRow, file_count: usize) -> Option<WatchKey> {
    let MediaRef { kind, id } = title;
    let TorrentFileRow { season, episode, .. } = *row;

    match kind {
        MediaKind::Movie if file_count > 1 => None,
        MediaKind::Movie => Some(WatchKey { kind, id, season: None, episode: None }),
        MediaKind::Tv if season.is_some() && episode.is_some() => Some(WatchKey { kind, id, season, episode }),
        MediaKind::Tv | MediaKind::Person => None,
    }
}

async fn shared_timecode(db: Option<&Store>, key: WatchKey) -> f64 {
    let Some(db) = db else { return 0.0 };

    match db.get_watch_timeline(key).await {
        Ok(timeline) => timeline.map_or(0.0, |(time, _)| time),
        Err(error) => {
            warn!(%error, "failed to load the position of a plugin's file");
            0.0
        }
    }
}

impl Places<'_> {
    async fn timecode(&self, row: &TorrentFileRow) -> f64 {
        let media = self.title.tmdb();
        let shared = media.and_then(|media| shared_key(media, row, self.file_count));

        match shared {
            Some(key) => shared_timecode(self.db, key).await,
            None => self.own.get(&row.path).map_or(0.0, |position| position.time.as_secs_f64()),
        }
    }
}

/// The row at `index` of a file that nobody has begun to watch.
#[must_use]
pub(crate) fn file_row(index: usize, file: &SourceFile, runtime_minutes: Option<u32>) -> TorrentFileRow {
    let position = u32::try_from(index).unwrap_or(u32::MAX);

    TorrentFileRow {
        id: i32::try_from(index).unwrap_or(i32::MAX),
        path: file.id.clone(),
        length: 0,
        timecode: 0.0,
        number: position.saturating_add(1),
        season: file.season,
        episode: file.episode,
        title: file.title.clone(),
        still_url: None,
        runtime_minutes,
        air_date: None,
    }
}

pub(crate) async fn open_release(request: OpenRelease) -> Result<ReleaseFiles, JobError> {
    let OpenRelease { registry, source, release, title, runtime_minutes, db } = request;
    let title = TitleRef::from(&title);
    let files = registry.files(&source, &release).await?;
    let own = registry.positions(&source, &card_key(title)).await?;
    let places = Places { title, db: db.as_deref(), own, file_count: files.len() };

    let mut rows = Vec::with_capacity(files.len());

    for (index, file) in files.iter().enumerate() {
        let row = file_row(index, file, runtime_minutes);
        let timecode = places.timecode(&row).await;

        rows.push(TorrentFileRow { timecode, ..row });
    }

    Ok(ReleaseFiles { rows: ReadyFiles::from_rows(release.id, rows), handles: files.into() })
}

/// The seconds that the file goes on from. Zero for one that was never watched.
pub(crate) async fn find_place(query: PlaceQuery) -> Result<f64, JobError> {
    let PlaceQuery { registry, source, title, file, db, history } = query;
    history.finish().await;

    let title = TitleRef::from(&title);
    let own = registry.positions(&source, &card_key(title)).await?;
    let places = Places { title, db: db.as_deref(), own, file_count: 1 };

    Ok(places.timecode(&file).await)
}

/// What the viewer has chosen for the release. The defaults when nothing was saved for it.
pub(crate) async fn find_prefs(registry: Arc<Registry>, key: ReleaseKey) -> Result<TorrentPlaybackPrefs, JobError> {
    let Some(stored) = registry.playback_prefs(&key).await? else { return Ok(TorrentPlaybackPrefs::default()) };

    let prefs = serde_json::from_str(&stored).unwrap_or_else(|error| {
        warn!(%error, "the playback prefs of a plugin's release are broken");
        TorrentPlaybackPrefs::default()
    });

    Ok(prefs)
}

pub(crate) async fn open_stream(call: StreamCall) -> Result<Stream, JobError> {
    let StreamCall { registry, source, file, reason } = call;

    Ok(registry.stream(&source, &file, reason).await?)
}

#[cfg(test)]
pub(crate) fn test_details(target: super::OpenTarget) -> MediaDetails {
    MediaDetails {
        id: target.id,
        kind: target.kind,
        title: String::from("Матрица"),
        original_title: Some(String::from("The Matrix")),
        romanized_title: None,
        imdb_id: Some(String::from("tt0133093")),
        original_language: None,
        tagline: None,
        overview: None,
        year: Some(1999),
        released: None,
        status: None,
        runtime_minutes: target.runtime_minutes,
        number_of_seasons: None,
        number_of_episodes: None,
        certification: None,
        vote: None,
        budget: None,
        genre_ids: Vec::new(),
        genres: Vec::new(),
        countries: Vec::new(),
        poster_path: None,
        backdrop_path: None,
        directors: Vec::new(),
        cast: Vec::new(),
        collection: Vec::new(),
        recommendations: Vec::new(),
        similar: Vec::new(),
        trailers: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use cinebox_core::TmdbId;
    use cinebox_net::NetConfig;
    use cinebox_plugins::{FileKey, Language, OldData, PluginId, Position};

    use super::*;
    use crate::screens::files::test_row;
    use crate::services::db_block_on;
    use crate::services::jobs::OpenTarget;
    use crate::title::plugin_card;

    const SERIES: OpenTarget = OpenTarget { kind: MediaKind::Tv, id: TmdbId::new(1399), runtime_minutes: Some(55) };
    const FILM: OpenTarget = OpenTarget { kind: MediaKind::Movie, id: TmdbId::new(603), runtime_minutes: Some(136) };
    const FILM_REF: MediaRef = MediaRef { kind: FILM.kind, id: FILM.id };
    const SERIES_REF: MediaRef = MediaRef { kind: SERIES.kind, id: SERIES.id };

    const PLUGIN: &str = r#"
import { definePlugin } from "cinebox";

export default definePlugin({
  id: "com.example.tv",
  name: "TV",
  version: "1.0.0",
  api: 1,
  hosts: [],
  extensions: {
    sources: {
      web: {
        title: "Web",
        match: () => ({ data: 1 }),
        releases: () => [{ id: "hd", title: "HD" }],
        files: () => [
          { id: "second", title: "The Kingsroad", season: 1, episode: 2 },
          { id: "extra", title: "Making of" },
        ],
        stream: () => ({ url: "https://example.com/1.mp4" }),
      },
    },
  },
});
"#;

    struct Installed {
        folder: PathBuf,
        registry: Arc<Registry>,
    }

    impl Installed {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("cinebox-sources-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();

            let registry = db_block_on(Registry::open(&folder, NetConfig::default(), Language::English)).unwrap();
            let code = PLUGIN.as_bytes().to_vec();
            let candidate = db_block_on(registry.look_at_file(String::from("index.ts"), code)).unwrap();
            db_block_on(registry.install(candidate, OldData::Erase)).unwrap();

            Self { folder, registry: Arc::new(registry) }
        }

        fn open(&self, target: OpenTarget, db: Arc<Store>) -> ReleaseFiles {
            let title = source_title(&test_details(target));
            let search = find_in_source(Arc::clone(&self.registry), web(), title);
            let found = db_block_on(search).unwrap().unwrap();

            let loading = load_releases(Arc::clone(&self.registry), web(), found);
            let mut releases = db_block_on(loading).unwrap();
            let release = releases.remove(0);

            let registry = Arc::clone(&self.registry);
            let runtime_minutes = target.runtime_minutes;
            let id = TitleId::Tmdb { kind: target.kind, id: target.id };
            let request = OpenRelease { registry, source: web(), release, title: id, runtime_minutes, db: Some(db) };

            db_block_on(open_release(request)).unwrap()
        }
    }

    impl Drop for Installed {
        fn drop(&mut self) {
            db_block_on(self.registry.close());

            // The database may still be closing; the system cleans its temporary folder up anyway.
            drop(std::fs::remove_dir_all(&self.folder));
        }
    }

    fn web() -> SourceId {
        SourceId { plugin: PluginId::parse("com.example.tv").unwrap(), source: String::from("web") }
    }

    fn memory() -> Arc<Store> {
        Arc::new(db_block_on(Store::memory()).unwrap())
    }

    fn timecodes(files: &ReleaseFiles) -> Vec<f64> {
        files.rows.files.iter().map(|row| row.timecode).collect()
    }

    #[test]
    fn a_film_is_named_to_sources_without_seasons() {
        let title = source_title(&test_details(FILM));

        let expected = Title {
            id: None,
            tmdb_id: Some(603),
            imdb_id: Some(String::from("tt0133093")),
            title: String::from("Матрица"),
            original_title: Some(String::from("The Matrix")),
            year: Some(1999),
            seasons: None,
        };
        assert_eq!(title, expected);
    }

    #[test]
    fn a_series_is_named_to_sources_with_every_season() {
        let series = MediaDetails { number_of_seasons: Some(2), ..test_details(SERIES) };

        let title = source_title(&series);

        assert_eq!(title.seasons, Some(vec![Season { number: 1 }, Season { number: 2 }]));
    }

    #[test]
    fn a_series_with_an_unknown_number_of_seasons_is_no_film() {
        let title = source_title(&test_details(SERIES));

        assert_eq!(title.seasons, Some(Vec::new()));
    }

    #[test]
    fn a_card_is_named_by_its_kind_and_id() {
        let film = card_key(FILM_REF);
        let series = card_key(SERIES_REF);

        assert_eq!(film, "movie:603");
        assert_eq!(series, "tv:1399");
    }

    #[test]
    fn a_card_of_a_plugin_is_named_by_the_plugin_and_its_id() {
        let card = card_key(&plugin_card("tv:1399"));

        assert_eq!(card, "plugin:test.films:tv:1399");
    }

    #[test]
    fn a_film_shares_its_position_with_torrents() {
        let shared = shared_key(FILM_REF, &test_row(0), 1);

        assert_eq!(shared, Some(WatchKey { kind: FILM.kind, id: FILM.id, season: None, episode: None }));
    }

    #[test]
    fn every_file_of_a_film_keeps_a_position_of_its_own() {
        let shared = shared_key(FILM_REF, &test_row(0), 2);

        assert_eq!(shared, None);
    }

    #[test]
    fn an_episode_without_a_season_keeps_a_position_of_its_own() {
        let episode = TorrentFileRow { episode: Some(2), ..test_row(0) };

        let shared = shared_key(SERIES_REF, &episode, 1);

        assert_eq!(shared, None);
    }

    #[test]
    fn files_become_rows_in_the_order_of_the_plugin() {
        let plugin = Installed::new("order");

        let files = plugin.open(SERIES, memory());

        let titles: Vec<&str> = files.rows.files.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["The Kingsroad", "Making of"]);
    }

    #[test]
    fn a_row_has_the_season_and_the_episode_of_its_file() {
        let plugin = Installed::new("numbers");

        let files = plugin.open(SERIES, memory());

        let episode = &files.rows.files[0];
        assert_eq!(episode.season, Some(1));
        assert_eq!(episode.episode, Some(2));
    }

    #[test]
    fn every_row_has_the_handle_of_its_file() {
        let plugin = Installed::new("handles");

        let files = plugin.open(SERIES, memory());

        let rows: Vec<&str> = files.rows.files.iter().map(|row| row.path.as_str()).collect();
        let handles: Vec<&str> = files.handles.iter().map(|file| file.id.as_str()).collect();
        assert_eq!(rows, handles);
    }

    #[test]
    fn a_numbered_episode_resumes_from_the_history_of_the_app() {
        let plugin = Installed::new("shared");
        let db = memory();
        let episode = WatchKey { kind: SERIES.kind, id: SERIES.id, season: Some(1), episode: Some(2) };
        db_block_on(db.upsert_watch_timeline(episode, 600.0, 3_300.0)).unwrap();

        let files = plugin.open(SERIES, db);

        assert_eq!(timecodes(&files), [600.0, 0.0]);
    }

    #[test]
    fn a_file_without_numbers_resumes_from_the_history_of_the_plugin() {
        let plugin = Installed::new("own");
        let card = card_key(SERIES_REF);
        let extra = FileKey { source: web(), card, file: String::from("extra") };
        let position = Position { time: Duration::from_secs(90), duration: Duration::from_mins(10) };
        db_block_on(plugin.registry.set_position(&extra, position)).unwrap();

        let files = plugin.open(SERIES, memory());

        assert_eq!(timecodes(&files), [0.0, 90.0]);
    }

    #[test]
    fn the_files_of_a_film_do_not_share_its_position() {
        let plugin = Installed::new("film-parts");
        let db = memory();
        let film = WatchKey { kind: FILM.kind, id: FILM.id, season: None, episode: None };
        db_block_on(db.upsert_watch_timeline(film, 600.0, 8_160.0)).unwrap();

        let files = plugin.open(FILM, db);

        assert_eq!(timecodes(&files), [0.0, 0.0]);
    }
}
