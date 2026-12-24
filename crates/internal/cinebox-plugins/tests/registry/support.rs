//! The data folder of the app, and a plugin that does whatever the test tells it.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::time::Duration;
use std::{env, fs, process, thread};

use cinebox_net::NetConfig;
use cinebox_plugins::{
    Call, CallError, Candidate, Card, Installed, Language, LookError, OldData, PluginId, Registry, RegistryError,
    SectionContent, SectionId, SectionPage, SectionRequest, Target,
};
use httpmock::MockServer;
use serde_json::Value;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// Makes [`run`] answer with the settings and the names in the storage.
pub(crate) const READ_ALL: &str = "return [settings, await storage.keys()]";

pub(crate) const FIRST_PAGE: SectionRequest = SectionRequest { page: 1, filter: BTreeMap::new() };

const SCRIPT_ID: &str = "com.example.tv";
const REMOVAL_ATTEMPTS: usize = 400;
const REMOVAL_PAUSE: Duration = Duration::from_millis(25);

/// A folder of the test alone. It is made before the registry, so that it is removed after it.
pub(crate) struct DataFolder(PathBuf);

/// A plugin that runs the code it is called with: see [`run`].
#[derive(Clone, Copy)]
pub(crate) struct Script<'text> {
    pub(crate) version: &'text str,

    /// More fields of the manifest, as they are written in JavaScript.
    pub(crate) fields: &'text str,

    /// What the plugin does while it loads.
    pub(crate) head: &'text str,
}

impl DataFolder {
    /// `test` has to differ from the names in the other tests.
    pub(crate) fn new(test: &str) -> Self {
        let path = env::temp_dir().join(format!("cinebox-registry-{test}-{}", process::id()));
        fs::create_dir(&path).unwrap();

        Self(path)
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The folders with the code of the installed [`Script`], one for each version.
    pub(crate) fn code_folders(&self) -> Vec<PathBuf> {
        let versions = fs::read_dir(self.path("plugins").join(SCRIPT_ID)).unwrap();

        versions.map(|version| version.unwrap().path()).collect()
    }

    pub(crate) async fn try_open(&self) -> Result<Registry, RegistryError> {
        Registry::open(&self.0, NetConfig::direct(), Language::English).await
    }

    pub(crate) async fn open(&self) -> Registry {
        self.try_open().await.unwrap()
    }
}

impl Drop for DataFolder {
    fn drop(&mut self) {
        // SQLite closes its files on a thread of its own, a moment after the registry is gone.
        for _ in 0..REMOVAL_ATTEMPTS {
            if fs::remove_dir_all(&self.0).is_ok() {
                return;
            }

            thread::sleep(REMOVAL_PAUSE);
        }

        assert!(thread::panicking(), "{} is still in use", self.0.display());
    }
}

impl Default for Script<'_> {
    fn default() -> Self {
        Self { version: "1.0.0", fields: "", head: "" }
    }
}

impl fmt::Display for Script<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { version, fields, head } = self;

        write!(
            formatter,
            "import {{ definePlugin, language, settings, storage }} from 'cinebox';
             const version = '{version}';
             {head}
             export default definePlugin({{
                 id: '{SCRIPT_ID}', name: 'TV', version, api: 1,
                 settings: {{
                     token: {{ type: 'secret', title: 'Token' }},
                     server: {{ type: 'url', title: 'Server' }},
                     isWild: {{ type: 'toggle', title: 'Wild' }},
                 }},
                 extensions: {{ sections: {{ script: {{
                     title: 'Script', load: ({{ code }}) => eval(`(async () => {{ ${{code}} }})()`),
                 }} }} }},
                 {fields}
             }});"
        )
    }
}

pub(crate) fn script_id() -> PluginId {
    PluginId::parse(SCRIPT_ID).unwrap()
}

/// Run `code`, the body of an async function, inside the installed [`Script`].
pub(crate) async fn run(registry: &Registry, code: &str) -> Result<Value, CallError> {
    let call = Call::new(Target::Load { section: "script".to_owned() }).option("code", code);

    registry.call(&script_id(), &call).await
}

/// What the app shows about the installed [`Script`].
pub(crate) fn shown(registry: &Registry) -> Installed {
    registry.plugin(&script_id()).unwrap()
}

pub(crate) async fn look(registry: &Registry, source: &str) -> Result<Candidate, LookError> {
    // Not `.ts`: imports that only the evaluated code uses would be dropped there.
    registry.look_at_file("index.js".to_owned(), source.as_bytes().to_vec()).await
}

/// Install `script` as a version of the plugin that is there, if one is.
pub(crate) async fn install(registry: &Registry, script: Script<'_>) {
    let candidate = look(registry, &script.to_string()).await.unwrap();
    registry.install(candidate, OldData::Keep).await.unwrap();
}

/// The [`Script`] with one section instead of its own, which has `functions`.
pub(crate) async fn install_section(folder: &DataFolder, functions: &str) -> Registry {
    let registry = folder.open().await;
    add_section(&registry, functions).await;

    registry
}

/// The plugin of [`install_section`] for a registry that is open.
pub(crate) async fn add_section(registry: &Registry, functions: &str) {
    let fields = format!(
        "hosts: ['*.example.com'],
         extensions: {{
             sections: {{ films: {{ title: 'Films', {functions} }} }},
             sources: {{ hd: {{
                 title: 'HD', match: () => false, releases: () => [], files: () => [], stream: () => null,
             }} }},
         }},"
    );
    install(registry, Script { fields: &fields, ..Script::default() }).await;
}

/// The section of [`install_section`].
pub(crate) fn films() -> SectionId {
    SectionId { plugin: script_id(), section: "films".to_owned() }
}

pub(crate) fn cards(page: SectionPage) -> Vec<Card> {
    let SectionContent::Grid { cards, .. } = page.content else { panic!("it must be a grid") };

    cards
}

/// Give the installed [`Script`] a secret and something in its storage.
pub(crate) async fn fill_in(registry: &Registry) {
    registry.set_setting(&script_id(), "token", "hunter2".into()).await.unwrap();
    run(registry, "await storage.set('list', ['a stored text'])").await.unwrap();
}

/// Whether some file of the database has `text` in it, deleted or not.
pub(crate) fn is_in_database(folder: &DataFolder, text: &str) -> bool {
    let has_text = |bytes: Vec<u8>| bytes.windows(text.len()).any(|window| window == text.as_bytes());
    let files = ["plugins.sqlite", "plugins.sqlite-wal"].map(|name| fs::read(folder.path(name)));

    files.into_iter().flatten().any(has_text)
}

/// A `.zip` with files given as path and text.
pub(crate) fn archive<T: AsRef<str>>(files: impl IntoIterator<Item = (T, T)>) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));

    for (path, text) in files {
        writer.start_file(path.as_ref(), SimpleFileOptions::default()).unwrap();
        writer.write_all(text.as_ref().as_bytes()).unwrap();
    }

    writer.finish().unwrap().into_inner()
}

/// A server on this machine that answers `body` at `path`.
pub(crate) async fn serve(path: &str, body: &str) -> MockServer {
    let server = MockServer::start_async().await;

    let mock = server.mock_async(|when, then| {
        when.path(path);
        then.status(200).body(body);
    });

    mock.await;

    server
}
