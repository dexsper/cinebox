//! `examples/plugin`: that it installs and does what authors will copy from it.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use cinebox_plugins::{
    Call, CallError, Card, CardId, CardShape, Language, OldData, Origin, PluginId, Poster, Registry, SectionContent,
    SectionId, SectionPage, SectionRequest, SettingValue, SourceId, Target, Title, TitleKind,
};
use httpmock::MockServer;
use serde_json::{Value, json};

use crate::support::{DataFolder, archive, serve};

const EXAMPLE_FOLDER: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/plugin");
const EXAMPLE_ID: &str = "com.example.test-videos";
const BUNNY_POSTER: &str = "https://video.blender.org/lazy-static/thumbnails/bf1f3fb5-b119-4f9f-9930-8e20e892b898.jpg";

const PLAYLIST: &str = "#EXTM3U\n\
                        #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=848x480,NAME=\"480\"\n\
                        small/index.m3u8\n\
                        #EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720\n\
                        /big.m3u8?token=1\n";

/// The example, installed from its archive.
struct Example {
    plugin: PluginId,

    registry: Registry,

    // Only owned. It is the last field, because the registry has to be gone before it.
    _folder: DataFolder,
}

impl Example {
    async fn install(test: &str) -> Self {
        let folder = DataFolder::new(test);
        let registry = folder.open().await;
        let candidate = registry.look_at_file("example.zip".to_owned(), packed()).await.unwrap();
        registry.install(candidate, OldData::Keep).await.unwrap();

        Self { plugin: PluginId::parse(EXAMPLE_ID).unwrap(), registry, _folder: folder }
    }

    async fn call(&self, call: Call) -> Result<Value, CallError> {
        self.registry.call(&self.plugin, &call).await
    }

    async fn answer(&self, call: Call) -> Value {
        self.call(call).await.unwrap()
    }

    async fn set(&self, key: &str, value: impl Into<SettingValue>) {
        self.registry.set_setting(&self.plugin, key, value.into()).await.unwrap();
    }

    async fn page(&self, section: &str, page: u32) -> Result<SectionPage, CallError> {
        let section = SectionId { plugin: self.plugin.clone(), section: section.to_owned() };

        self.registry.load_section(&section, &SectionRequest { page, filter: BTreeMap::new() }).await
    }

    fn source(&self) -> SourceId {
        SourceId { plugin: self.plugin.clone(), source: "videos".to_owned() }
    }

    /// The files of all releases of a title, as the app gets to them one step after another.
    async fn files_of(&self, title: Value) -> Vec<Value> {
        let matched = self.answer(find_match(title.clone())).await;
        let find_releases = Call::new(Target::Releases { source: "videos".to_owned() }).option("title", title);
        let releases = self.answer(find_releases.option("data", matched["data"].clone())).await;
        let mut files = Vec::new();

        for release in list(&releases) {
            let find_files = Call::new(Target::Files { source: "videos".to_owned() }).subject(release.clone());
            files.extend_from_slice(list(&self.answer(find_files).await));
        }

        files
    }
}

/// Every file of the example, packed as an author would do it.
fn packed() -> Vec<u8> {
    let paths = fs::read_dir(EXAMPLE_FOLDER).unwrap().map(|entry| entry.unwrap().path());
    let name = |path: &PathBuf| path.file_name().unwrap().to_str().unwrap().to_owned();

    archive(paths.map(|path| (name(&path), fs::read_to_string(&path).unwrap())))
}

fn load(section: &str) -> Call {
    Call::new(Target::Load { section: section.to_owned() }).option("page", 1)
}

fn find_match(title: Value) -> Call {
    Call::new(Target::Match { source: "videos".to_owned() }).subject(title)
}

fn stream(file: &Value) -> Call {
    Call::new(Target::Stream { source: "videos".to_owned() }).subject(file.clone())
}

fn list(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn ids(cards: &Value) -> Vec<&str> {
    list(&cards["items"]).iter().map(|card| card["id"].as_str().unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn it_installs_from_its_archive_without_a_remark() {
    let example = Example::install("example-install").await;
    let plugin = example.registry.plugin(&example.plugin).unwrap();
    let manifest = plugin.manifest();
    let sections: Vec<&str> = manifest.sections.iter().map(|section| section.id.as_str()).collect();

    assert_eq!(manifest.warnings, []);
    assert_eq!(sections, ["videos", "films", "own"]);
    assert_eq!((manifest.settings.len(), manifest.sources.len(), manifest.search.len()), (5, 1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn videos_come_in_pages() {
    let example = Example::install("example-pages").await;

    let first = example.answer(load("videos")).await;
    let second = example.answer(load("videos").option("page", 2)).await;

    assert_eq!(ids(&first), ["big-buck-bunny", "sintel", "tears-of-steel", "elephants-dream"]);
    assert_eq!(ids(&second), ["caminandes", "unified-streaming"]);
    assert_eq!((&first["hasMore"], &second["hasMore"]), (&json!(true), &json!(false)));
}

#[tokio::test(flavor = "multi_thread")]
async fn videos_are_filtered_by_kind() {
    let example = Example::install("example-filter").await;

    let live = example.answer(load("videos").option("filter", json!({ "kind": "live" }))).await;

    assert_eq!(ids(&live), ["unified-streaming"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn films_are_cards_of_tmdb() {
    let example = Example::install("example-films").await;

    let films = example.answer(load("films")).await;

    assert_eq!(films["items"][0], json!({ "title": "Big Buck Bunny", "tmdb": { "kind": "movie", "id": 10378 } }));
    assert_eq!(films["maxAge"], json!(86_400));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_can_show_its_cards() {
    let example = Example::install("example-cards").await;

    let SectionPage { content, max_age } = example.page("videos", 1).await.unwrap();

    let SectionContent::Grid { cards, has_more } = content else { panic!("the videos are a grid") };
    let bunny = Card {
        id: CardId::Tmdb { kind: TitleKind::Movie, id: 10_378 },
        title: Some("Big Buck Bunny".to_owned()),
        poster: Poster::parse(BUNNY_POSTER),
        shape: CardShape::Wide,
        note: Some("2008".to_owned()),
        play: None,
        origin: Origin::default(),
    };
    assert_eq!((cards.len(), has_more, max_age), (4, true, None));
    assert_eq!(cards[0], bunny);
}

#[tokio::test(flavor = "multi_thread")]
async fn its_films_are_shown_for_a_day() {
    let example = Example::install("example-age").await;

    let films = example.page("films", 1).await.unwrap();

    assert_eq!(films.max_age, Some(Duration::from_hours(24)));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_live_channel_is_played_from_its_card() {
    let example = Example::install("example-play").await;
    let page = example.page("videos", 2).await.unwrap();
    let SectionContent::Grid { cards, .. } = page.content else { panic!("the videos are a grid") };
    let [series, channel] = &cards[..] else { panic!("the second page has two cards") };

    let play = channel.play.as_ref().unwrap();
    let stream = example.registry.stream(&example.source(), &play.file, None).await.unwrap();

    assert_eq!(series.play, None);
    assert_eq!((channel.id.clone(), play.source.as_str()), (CardId::Own("unified-streaming".to_owned()), "videos"));
    assert!(stream.is_live);
}

#[tokio::test(flavor = "multi_thread")]
async fn its_own_card_is_matched_by_the_id() {
    let example = Example::install("example-own-id").await;
    let title = Title {
        id: Some("caminandes".to_owned()),
        tmdb_id: None,
        imdb_id: None,
        title: "Caminandes".to_owned(),
        original_title: None,
        year: None,
        seasons: None,
    };

    let found = example.registry.find_title(&example.source(), &title).await.unwrap().unwrap();

    assert_eq!(found.data["id"], json!("caminandes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn search_looks_for_a_part_of_the_title() {
    let example = Example::install("example-search").await;
    let find = Call::new(Target::Find { search: "videos".to_owned() });

    let found = example.answer(find.option("query", " STEEL").option("page", 1)).await;

    assert_eq!(ids(&found), ["tears-of-steel"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn every_video_leads_to_its_streams() {
    let example = Example::install("example-streams").await;
    let first = example.answer(load("videos")).await;
    let second = example.answer(load("videos").option("page", 2)).await;
    let mut played = Vec::new();

    for id in ids(&first).into_iter().chain(ids(&second)) {
        for file in example.files_of(json!({ "id": id })).await {
            // Asks a server on the internet.
            if file["hasQualityList"] == json!(true) {
                continue;
            }

            let stream = example.answer(stream(&file).option("reason", "expired")).await;

            assert!(stream["url"].as_str().unwrap().starts_with("https://"), "{stream}");
            played.push(file["id"].clone());
        }
    }

    let expected = json!([
        "big-buck-bunny/mp4",
        "big-buck-bunny/no-extension",
        "big-buck-bunny/short-lived",
        "sintel/mp4",
        "tears-of-steel/mp4",
        "elephants-dream/mp4",
        "caminandes/1",
        "caminandes/2",
        "caminandes/3",
        "unified-streaming/hls",
    ]);

    assert_eq!(json!(played), expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_film_of_the_app_is_matched_by_its_imdb_id() {
    let example = Example::install("example-imdb").await;

    let sintel = example.answer(find_match(json!({ "tmdbId": 45745, "imdbId": "tt1727587" }))).await;
    let unknown = example.answer(find_match(json!({ "tmdbId": 45745, "imdbId": "tt0133093" }))).await;

    assert_eq!(sintel["data"]["id"], json!("sintel"));
    assert_eq!(unknown, json!(false));
}

#[tokio::test(flavor = "multi_thread")]
async fn every_title_is_matched_when_the_user_wants_it() {
    let example = Example::install("example-any-title").await;
    example.set("isForAnyTitle", true).await;

    let film = example.answer(find_match(json!({ "imdbId": "tt0133093" }))).await;
    let series = example.answer(find_match(json!({ "imdbId": "tt0944947", "seasons": [{}] }))).await;

    assert_eq!((&film["data"]["kind"], &series["data"]["kind"]), (&json!("film"), &json!("series")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_that_expired_is_replaced() {
    let example = Example::install("example-expired").await;
    let files = example.files_of(json!({ "id": "big-buck-bunny" })).await;
    let file = files.iter().find(|file| file["isShortLived"] == json!(true)).unwrap();

    let first = example.answer(stream(file)).await;
    let second = example.answer(stream(file).option("reason", "expired")).await;

    assert_eq!(first["url"], json!("https://httpbin.org/status/403"));
    assert_eq!(second["url"], file["stream"]["url"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_last_position_is_on_the_card() {
    let example = Example::install("example-progress").await;
    let files = example.files_of(json!({ "id": "caminandes" })).await;
    let progress = Call::new(Target::Progress { source: "videos".to_owned() }).subject(files[1].clone());

    example.answer(progress.option("positionSeconds", 150.5)).await;
    let series = example.answer(load("videos").option("filter", json!({ "kind": "series" }))).await;

    assert_eq!(series["items"][0]["note"], json!("Gran Dillama, 2 min"));
}

#[tokio::test(flavor = "multi_thread")]
async fn its_own_texts_are_in_the_language_of_the_app() {
    let example = Example::install("example-language").await;
    let progress = Call::new(Target::Progress { source: "videos".to_owned() });
    let film = json!({ "id": "sintel/mp4", "title": "MP4" });
    example.answer(progress.subject(film).option("positionSeconds", 60)).await;

    for (language, note, request) in [
        (Language::English, "MP4, 1 min", "fill in the address of your list"),
        (Language::Russian, "MP4, 1 мин", "укажите адрес своего списка"),
        (Language::Ukrainian, "MP4, 1 хв", "вкажіть адресу свого списку"),
    ] {
        example.registry.set_language(language);

        assert_eq!(example.answer(load("videos")).await["items"][1]["note"], json!(note));
        assert_eq!(example.call(load("own")).await, Err(CallError::NeedsLogin(request.to_owned())));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_own_list_asks_for_its_address() {
    let example = Example::install("example-login").await;
    let needs_login = Err(CallError::NeedsLogin("fill in the address of your list".to_owned()));

    assert_eq!(example.call(load("own")).await, needs_login);
    assert_eq!(example.call(Call::new(Target::Action { setting: "check".to_owned() })).await, needs_login);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_own_list_is_read_with_the_password() {
    let example = Example::install("example-own-list").await;
    let server = MockServer::start_async().await;
    let videos = json!([{ "id": "home", "title": "Home", "kind": "film", "note": "2026", "releases": [] }]);

    let open = server.mock_async(|when, then| {
        when.path("/list.json").header("authorization", "Bearer hunter2");
        then.status(200).json_body(videos);
    });
    open.await;

    let closed = server.mock_async(|when, then| {
        when.path("/list.json").header_missing("authorization");
        then.status(401);
    });
    closed.await;

    example.set("server", server.url("/list.json")).await;
    let refused = example.call(load("own")).await;
    example.set("password", "hunter2").await;
    let own = example.answer(load("own")).await;

    assert_eq!(refused, Err(CallError::NeedsLogin("the server does not take this password".to_owned())));
    assert_eq!(ids(&own), ["home"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn qualities_are_read_from_the_playlist() {
    let example = Example::install("example-qualities").await;
    let server = serve("/tv/index.m3u8", PLAYLIST).await;
    let file = json!({
        "id": "home/hls", "title": "HLS", "hasQualityList": true,
        "stream": { "url": server.url("/tv/index.m3u8"), "type": "hls" },
    });
    example.set("server", server.base_url()).await;
    example.set("quality", "480").await;

    let played = example.answer(stream(&file)).await;
    let qualities = json!([
        { "id": "720", "title": "720p", "url": server.url("/big.m3u8?token=1") },
        { "id": "480", "title": "480p", "url": server.url("/tv/small/index.m3u8") },
    ]);

    assert_eq!(played["qualities"], qualities);
    assert_eq!(played["url"], qualities[1]["url"]);
}
