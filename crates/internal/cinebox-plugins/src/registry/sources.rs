//! The sources of plugins: from a title to the address of its video.

use std::time::Duration;

use serde_json::json;

use super::Registry;
use crate::manifest::PluginId;
use crate::runtime::{Call, CallError, Target};
use crate::source::{
    FoundTitle, Progress, Release, SourceFile, Stream, StreamReason, Title, read_files, read_match, read_releases,
    read_stream,
};
use crate::store::SourceId;

// The user waits for the slowest source before choosing one.
const MATCH_TIMEOUT: Duration = Duration::from_secs(8);

impl Registry {
    /// `None` when the source does not have `title`.
    pub async fn find_title(&self, source: &SourceId, title: &Title) -> Result<Option<FoundTitle>, CallError> {
        let target = Target::Match { source: source.source.clone() };
        let call = Call::new(target).subject(json!(title)).timeout(MATCH_TIMEOUT);
        let answer = self.call(&source.plugin, &call).await?;

        self.noted(&source.plugin, read_match(title, answer))
    }

    pub async fn releases(&self, source: &SourceId, found: &FoundTitle) -> Result<Vec<Release>, CallError> {
        let target = Target::Releases { source: source.source.clone() };
        let call = Call::new(target).subject(json!({ "title": found.title, "data": found.data }));
        let answer = self.call(&source.plugin, &call).await?;

        self.noted(&source.plugin, read_releases(answer))
    }

    pub async fn files(&self, source: &SourceId, release: &Release) -> Result<Vec<SourceFile>, CallError> {
        let target = Target::Files { source: source.source.clone() };
        let call = Call::new(target).subject(release.answer.clone());
        let answer = self.call(&source.plugin, &call).await?;

        self.noted(&source.plugin, read_files(answer))
    }

    /// Asked right before `file` is played, because links expire. `reason` says why the last link was not enough.
    pub async fn stream(
        &self,
        source: &SourceId,
        file: &SourceFile,
        reason: Option<StreamReason>,
    ) -> Result<Stream, CallError> {
        let target = Target::Stream { source: source.source.clone() };
        let mut call = Call::new(target).subject(file.answer.clone());

        if let Some(reason) = reason {
            call = call.option("reason", json!(reason));
        }

        let answer = self.call(&source.plugin, &call).await?;
        let record = self.inner.ledger.get(&source.plugin).ok_or(CallError::Unavailable)?;
        let access = record.current.configuration(self.inner.language()).access;

        self.noted(&source.plugin, read_stream(&answer, |url| access.can_play(url)))
    }

    /// Does nothing when the source does not ask for the progress.
    pub async fn tell_progress(
        &self,
        source: &SourceId,
        file: &SourceFile,
        progress: Progress,
    ) -> Result<(), CallError> {
        let record = self.inner.ledger.get(&source.plugin).ok_or(CallError::Unavailable)?;
        let mut sources = record.current.manifest.sources.iter();
        if !sources.any(|known| known.id == source.source && known.has_progress) {
            return Ok(());
        }

        let target = Target::Progress { source: source.source.clone() };
        let call = Call { options: progress.options(), ..Call::new(target).subject(file.answer.clone()) };
        self.call(&source.plugin, &call).await?;

        Ok(())
    }

    fn noted<T>(&self, plugin: &PluginId, answer: Result<T, CallError>) -> Result<T, CallError> {
        // `Registry::call` remembers only errors of its own.
        answer.inspect_err(|error| self.inner.remember_error(plugin, error))
    }
}

#[cfg(test)]
mod tests {
    use cinebox_net::NetConfig;

    use super::*;
    use crate::manifest::Language;
    use crate::registry::OldData;
    use crate::source::ProgressEvent;
    use crate::test_folder::TestFolder;

    const PLUGIN_ID: &str = "com.example.tv";
    const LOCAL_STREAM: &str = "stream: () => ({ url: 'http://192.168.1.5:8096/video' })";

    struct Setup {
        registry: Registry,

        // Only owned. After the registry, which has to be gone before it.
        _folder: TestFolder,
    }

    impl Setup {
        async fn new(test: &str, functions: &str) -> Self {
            // Tests run at once, so each needs a folder of its own.
            let folder = TestFolder::new(&format!("sources-{test}"));
            let registry = Registry::open(folder.path(), NetConfig::direct(), Language::English).await.unwrap();
            let code = plugin_code(functions).into_bytes();
            let candidate = registry.look_at_file("index.js".to_owned(), code).await.unwrap();
            registry.install(candidate, OldData::Keep).await.unwrap();

            Self { registry, _folder: folder }
        }

        fn last_error(&self) -> Option<CallError> {
            self.registry.plugin(&plugin()).unwrap().last_error().cloned()
        }
    }

    fn plugin_code(functions: &str) -> String {
        // JavaScript keeps the last of two fields with one name, so `functions` come after the defaults.
        format!(
            "import {{ definePlugin }} from 'cinebox';
             export default definePlugin({{
                 id: '{PLUGIN_ID}', name: 'TV', version: '1.0.0', api: 1,
                 settings: {{ server: {{ type: 'url', title: 'Server' }} }},
                 extensions: {{ sources: {{ hd: {{
                     title: 'HD', match: () => false, releases: () => [], files: () => [], stream: () => null,
                     {functions}
                 }} }} }},
             }});"
        )
    }

    fn plugin() -> PluginId {
        PluginId::parse(PLUGIN_ID).unwrap()
    }

    fn source() -> SourceId {
        SourceId { plugin: plugin(), source: "hd".to_owned() }
    }

    fn title() -> Title {
        Title {
            tmdb_id: 603,
            imdb_id: Some("tt0133093".to_owned()),
            title: "The Matrix".to_owned(),
            original_title: None,
            year: Some(1999),
            seasons: None,
        }
    }

    fn release() -> Release {
        let answer = json!({ "id": "1", "title": "1080p", "token": "abc" });

        Release { id: "1".to_owned(), title: "1080p".to_owned(), voice: None, quality: None, answer }
    }

    fn file() -> SourceFile {
        let answer = json!({ "id": "7", "title": "Film", "token": "abc" });

        SourceFile { id: "7".to_owned(), title: "Film".to_owned(), season: None, episode: None, answer }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_source_finds_a_title_by_what_the_app_knows_of_it() {
        let setup = Setup::new("match", "match: (title) => ({ data: [title.tmdbId, title.imdbId] })").await;

        let found = setup.registry.find_title(&source(), &title()).await.unwrap();

        assert_eq!(found, Some(FoundTitle { title: title(), data: json!([603, "tt0133093"]) }));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_source_without_the_title_finds_nothing() {
        let setup = Setup::new("no-match", "").await;

        let found = setup.registry.find_title(&source(), &title()).await;

        assert_eq!(found, Ok(None));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn releases_are_asked_for_with_the_title_and_its_data() {
        let functions = "releases: ({ title, data }) => [{ id: data.slug, title: title.title }]";
        let setup = Setup::new("releases", functions).await;
        let found = FoundTitle { title: title(), data: json!({ "slug": "matrix" }) };

        let releases = setup.registry.releases(&source(), &found).await.unwrap();

        let answer = json!({ "id": "matrix", "title": "The Matrix" });
        let title = "The Matrix".to_owned();
        let expected = Release { id: "matrix".to_owned(), title, voice: None, quality: None, answer };
        assert_eq!(releases, [expected]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_release_goes_back_to_the_plugin_whole() {
        let setup = Setup::new("files", "files: ({ token }) => [{ id: token, title: 'Film' }]").await;

        let files = setup.registry.files(&source(), &release()).await.unwrap();

        assert_eq!(files.len(), 1);
        assert_eq!(files[0].id, "abc");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_link_is_asked_for_with_the_file_and_the_reason() {
        let functions = "stream: ({ token }, { reason }) => ({ url: `https://cdn.example.com/${token}/${reason}` })";
        let setup = Setup::new("reason", functions).await;

        let stream = setup.registry.stream(&source(), &file(), Some(StreamReason::Failed)).await.unwrap();

        assert_eq!(stream.url, "https://cdn.example.com/abc/failed");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_link_into_the_local_network_is_refused() {
        let setup = Setup::new("local", LOCAL_STREAM).await;

        let error = setup.registry.stream(&source(), &file(), None).await.unwrap_err();

        assert!(matches!(error, CallError::WrongAnswer { .. }), "{error:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_wrong_answer_is_the_last_error_of_the_plugin() {
        let setup = Setup::new("last-error", LOCAL_STREAM).await;

        let error = setup.registry.stream(&source(), &file(), None).await.unwrap_err();

        assert_eq!(setup.last_error(), Some(error));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_link_to_the_server_in_the_settings_is_fine() {
        let setup = Setup::new("own-server", LOCAL_STREAM).await;
        setup.registry.set_setting(&plugin(), "server", "http://192.168.1.5:8096".into()).await.unwrap();

        let stream = setup.registry.stream(&source(), &file(), None).await.unwrap();

        assert_eq!(stream.url, "http://192.168.1.5:8096/video");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_source_hears_how_far_its_file_was_watched() {
        let functions = "onProgress: ({ token }, { event, positionSeconds, durationSeconds }) => {
                             throw new Error([token, event, positionSeconds, durationSeconds].join(' '));
                         }";
        let setup = Setup::new("progress", functions).await;
        let position = Duration::from_secs(90);
        let duration = Duration::from_mins(2);
        let progress = Progress { event: ProgressEvent::Stop, position, duration };

        let error = setup.registry.tell_progress(&source(), &file(), progress).await.unwrap_err();

        let heard = error.to_string();
        assert!(heard.starts_with("Error: abc stop 90 120 ("), "{heard}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_source_that_does_not_ask_for_the_progress_is_not_started_for_it() {
        let setup = Setup::new("no-progress", "").await;
        let position = Duration::from_secs(90);
        let duration = Duration::from_mins(2);
        let progress = Progress { event: ProgressEvent::Start, position, duration };

        setup.registry.tell_progress(&source(), &file(), progress).await.unwrap();

        let running = setup.registry.inner.living.plugins();
        assert_eq!(running, []);
    }
}
