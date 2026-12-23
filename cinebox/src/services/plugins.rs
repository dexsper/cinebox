//! The plugins of the app. Screens reach them only through here.

use std::convert::Infallible;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use cinebox_core::{AppDirs, Settings, StoreError, UiLanguage};
use cinebox_net::NetConfig;
use cinebox_plugins::{
    Call, Candidate, Installed, Language, OldData, PluginId, Registry, RegistryError, SettingValue, SourceId, Target,
    Update, UpdateCheck,
};
use egui_async::Bind;
use tracing::{error, info, warn};

use super::db_block_on;
use super::jobs::{JobError, net_config};

/// How soon a server that gave no answer is asked again. One that did is left alone for a day.
const UPDATE_RETRY: Duration = Duration::from_hours(1);

pub(crate) struct Plugins {
    /// `None` when the platform has no place for data.
    folder: Option<PathBuf>,
    access: Access,
    told: Option<Surroundings>,
    /// Ends with the plugins that can go on to a new version without a question.
    update_look: Bind<Vec<PluginId>, Infallible>,
    looked_at: Option<f64>,
    ready: Vec<PluginId>,
    update: Bind<(), Infallible>,
}

/// Whether the plugins can be used now.
pub(crate) enum Access {
    /// There are none. It stays so until the user adds one, and nothing is created on disk.
    Closed,
    Opening(Bind<Registry, JobError>),
    Open(Arc<Registry>),
    Failed(JobError),
}

/// The settings of the app that plugins depend on.
#[derive(Clone, PartialEq, Eq)]
struct Surroundings {
    net: NetConfig,
    language: Language,
}

/// Where a plugin that the user wants to add comes from.
pub(crate) enum Addition {
    Link(String),
    File { name: String, contents: Vec<u8> },
}

/// A source that titles can be played from now. The texts are in the language of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SourceEntry {
    pub id: SourceId,
    pub title: String,
    pub plugin_name: String,
}

/// What the user decided about a plugin.
#[derive(Debug)]
pub(crate) enum Change {
    TurnOn(PluginId),
    TurnOff(PluginId),
    Install {
        candidate: Box<Candidate>,
        old_data: OldData,
    },
    /// The user agrees to the version that waits and goes on to it.
    Update {
        plugin: PluginId,
        update: Box<Update>,
    },
    Remove(PluginId),
}

impl Surroundings {
    fn of(settings: &Settings) -> Self {
        Self { net: net_config(settings), language: language(settings.general.language) }
    }
}

impl Plugins {
    /// The plugins in the app's data folder, opened at once if there are any.
    pub(crate) fn system(settings: &Settings) -> Self {
        let mut plugins = Self::new(AppDirs::system().ok().map(|dirs| dirs.data));

        if plugins.folder.as_deref().is_some_and(Registry::is_used) {
            plugins.open(settings);
        }

        plugins
    }

    pub(crate) fn new(folder: Option<PathBuf>) -> Self {
        Self {
            folder,
            access: Access::Closed,
            told: None,
            update_look: Bind::new(true),
            looked_at: None,
            ready: Vec::new(),
            update: Bind::new(true),
        }
    }

    #[must_use]
    pub(crate) fn access(&self) -> &Access {
        &self.access
    }

    /// `None` while the plugins are not open.
    #[must_use]
    pub(crate) fn registry(&self) -> Option<&Arc<Registry>> {
        match &self.access {
            Access::Open(registry) => Some(registry),
            Access::Closed | Access::Opening(_) | Access::Failed(_) => None,
        }
    }

    /// The language the plugins answer in. `None` while they are not open.
    #[must_use]
    pub(crate) fn language(&self) -> Option<Language> {
        self.told.as_ref().map(|told| told.language)
    }

    #[must_use]
    pub(crate) fn sources(&self) -> Vec<SourceEntry> {
        let Some(registry) = self.registry() else { return Vec::new() };

        let Some(told) = &self.told else { return Vec::new() };

        let installed = registry.installed();
        let running = installed.iter().filter(|plugin| is_running(plugin));

        running.flat_map(|plugin| source_entries(plugin, told.language)).collect()
    }

    /// Whether [`Self::sources`] has any. Cheap enough for every frame.
    #[must_use]
    pub(crate) fn has_sources(&self) -> bool {
        let Some(registry) = self.registry() else { return false };

        registry.installed().iter().any(|installed| {
            let mut sources = installed.manifest().sources.iter();

            is_running(installed) && sources.any(|source| source.has_releases)
        })
    }

    /// Whether the user still has the source, even if its plugin stopped after an error.
    #[must_use]
    pub(crate) fn has_source(&self, source: &SourceId) -> bool {
        let Some(registry) = self.registry() else { return false };

        let Some(installed) = registry.plugin(&source.plugin) else { return false };

        let mut sources = installed.manifest().sources.iter();
        let is_known = sources.any(|known| known.id == source.source);

        is_known && installed.is_on()
    }

    /// Opens the plugins unless they are open or about to be. After a failure this tries once more.
    pub(crate) fn open(&mut self, settings: &Settings) {
        match self.access {
            Access::Closed | Access::Failed(_) => {}
            Access::Opening(_) | Access::Open(_) => return,
        }

        let Some(folder) = self.folder.clone() else {
            let missing = StoreError::NoDataDir(io::ErrorKind::NotFound.into());
            self.access = Access::Failed(missing.into());
            return;
        };

        let Surroundings { net, language } = Surroundings::of(settings);
        let mut opening = Bind::new(true);
        opening.request(async move {
            if let Err(source) = tokio::fs::create_dir_all(&folder).await {
                return Err(RegistryError::Folder { path: folder, source }.into());
            }

            Ok(Registry::open(&folder, net, language).await?)
        });

        self.access = Access::Opening(opening);
    }

    /// Once a frame: takes in the plugins that were opened and tells them about changed settings.
    pub(crate) fn poll(&mut self, settings: &Settings) {
        self.finish_opening();

        let Access::Open(registry) = &self.access else { return };

        let now = Surroundings::of(settings);

        if self.told.as_ref() == Some(&now) {
            return;
        }

        registry.set_network(now.net.clone());
        registry.set_language(now.language);
        self.told = Some(now);
    }

    fn finish_opening(&mut self) {
        let Access::Opening(opening) = &mut self.access else { return };
        let Some(opened) = opening.take() else { return };

        self.access = match opened {
            Ok(registry) => Access::Open(Arc::new(registry)),
            Err(error) => {
                error!(%error, "plugins unavailable");
                Access::Failed(error)
            }
        };
    }

    /// Looks for new versions once a day and goes on to those the user need not be asked about. That stops a plugin
    /// that runs, so this is for a moment when nobody uses one. `now` is the egui time.
    pub(crate) fn keep_up_to_date(&mut self, now: f64) {
        let Access::Open(registry) = &self.access else { return };

        if self.update_look.is_pending() || self.update.is_pending() {
            return;
        }

        if let Some(ready) = self.update_look.take_ok() {
            self.ready = ready;
        }

        // One at a time, because the user may begin to use plugins between two of them.
        if let Some(plugin) = self.ready.pop() {
            self.update.request(update(Arc::clone(registry), plugin));
            return;
        }

        let is_recent = self.looked_at.is_some_and(|at| now - at < UPDATE_RETRY.as_secs_f64());

        if is_recent {
            return;
        }

        self.looked_at = Some(now);
        self.update_look.request(look_for_updates(Arc::clone(registry)));
    }

    /// Fill in a setting of a plugin. Waits for the disk only, as saving the app's own settings does.
    pub(crate) fn set_setting(&self, plugin: &PluginId, key: &str, value: SettingValue) -> Result<(), JobError> {
        let Some(registry) = self.registry() else { return Ok(()) };

        Ok(db_block_on(registry.set_setting(plugin, key, value))?)
    }

    /// Before the app exits, or a plugin that is just starting would be taken for one that brought the app down.
    pub(crate) fn close(&self) {
        if let Some(registry) = self.registry() {
            db_block_on(registry.close());
        }
    }
}

fn is_running(installed: &Installed) -> bool {
    installed.is_on() && installed.stop_reason().is_none()
}

fn source_entries(installed: &Installed, language: Language) -> impl Iterator<Item = SourceEntry> {
    let manifest = installed.manifest();
    let with_releases = manifest.sources.iter().filter(|source| source.has_releases);

    with_releases.map(move |source| SourceEntry {
        id: SourceId { plugin: manifest.id.clone(), source: source.id.clone() },
        title: source.title.get(language).to_owned(),
        plugin_name: manifest.name.get(language).to_owned(),
    })
}

async fn look_for_updates(registry: Arc<Registry>) -> Result<Vec<PluginId>, Infallible> {
    let now = SystemTime::now();

    for plugin in registry.due_updates(now) {
        match registry.prepare_update(&plugin, now).await {
            Ok(check) => info!(%plugin, ?check, "looked for a new version of the plugin"),
            Err(error) => warn!(%plugin, %error, "cannot look for a new version of the plugin"),
        }
    }

    let mut installed = registry.installed();
    installed.retain(has_ready_update);

    Ok(installed.iter().map(|installed| installed.manifest().id.clone()).collect())
}

async fn update(registry: Arc<Registry>, plugin: PluginId) -> Result<(), Infallible> {
    // The user may have updated or removed it in the meantime.
    if !registry.plugin(&plugin).as_ref().is_some_and(has_ready_update) {
        return Ok(());
    }

    if let Err(error) = registry.apply_update(&plugin).await {
        warn!(%plugin, %error, "cannot update the plugin");
    }

    Ok(())
}

fn has_ready_update(installed: &Installed) -> bool {
    installed.update().is_some_and(Update::is_ready)
}

pub(crate) async fn look_at(registry: Arc<Registry>, addition: Addition) -> Result<Box<Candidate>, JobError> {
    let looked = match addition {
        Addition::Link(link) => registry.look_at_link(&link).await,
        Addition::File { name, contents } => registry.look_at_file(name, contents).await,
    };

    Ok(Box::new(looked.map_err(RegistryError::from)?))
}

pub(crate) async fn change(registry: Arc<Registry>, change: Change) -> Result<(), JobError> {
    match change {
        Change::TurnOn(plugin) => registry.turn_on(&plugin).await?,
        Change::TurnOff(plugin) => registry.turn_off(&plugin).await?,
        Change::Install { candidate, old_data } => registry.install(*candidate, old_data).await?,
        Change::Update { plugin, update } => {
            registry.agree_to_update(&plugin, &update).await?;
            registry.apply_update(&plugin).await?;
        }
        Change::Remove(plugin) => registry.remove(&plugin).await?,
    }

    Ok(())
}

/// Looks for a new version because the user asked to, and goes on to it unless there is something to agree to first.
pub(crate) async fn check_update(registry: Arc<Registry>, plugin: PluginId) -> Result<UpdateCheck, JobError> {
    let check = registry.prepare_update(&plugin, SystemTime::now()).await?;

    if check == UpdateCheck::Ready {
        registry.apply_update(&plugin).await?;
    }

    Ok(check)
}

/// Runs the function behind a button among the plugin's settings.
pub(crate) async fn run_action(registry: Arc<Registry>, plugin: PluginId, setting: String) -> Result<(), JobError> {
    registry.call(&plugin, &Call::new(Target::Action { setting })).await?;

    Ok(())
}

#[must_use]
pub(crate) fn language(language: UiLanguage) -> Language {
    match language {
        UiLanguage::English => Language::English,
        UiLanguage::Russian => Language::Russian,
        UiLanguage::Ukrainian => Language::Ukrainian,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use cinebox_plugins::Title;

    use super::*;

    const PLUGIN: &str = r#"
import { definePlugin } from "cinebox";

export default definePlugin({
  id: "com.example.films",
  name: "Films",
  version: "1.0.0",
  api: 1,
  hosts: [],
  extensions: {
    sources: {
      hd: {
        title: "HD",
        match: () => new Uint8Array(2 ** 30),
        releases: () => [],
        files: () => [],
        stream: () => ({ url: "https://example.com/1.mp4" }),
      },
    },
  },
});
"#;

    /// The plugin in a folder of its own, which is removed with it.
    pub(crate) struct TestPlugin {
        folder: PathBuf,
        pub plugins: Plugins,
    }

    impl TestPlugin {
        /// `name` has to differ from the names in the other tests.
        pub(crate) fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("cinebox-service-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();

            let opening = Registry::open(&folder, NetConfig::default(), Language::English);
            let registry = Arc::new(db_block_on(opening).unwrap());
            let addition = Addition::File { name: String::from("index.ts"), contents: PLUGIN.into() };
            let candidate = db_block_on(look_at(Arc::clone(&registry), addition)).unwrap();
            let install = Change::Install { candidate, old_data: OldData::Erase };
            db_block_on(change(Arc::clone(&registry), install)).unwrap();

            Self { folder, plugins: Plugins { access: Access::Open(registry), ..Plugins::new(None) } }
        }

        fn registry(&self) -> &Arc<Registry> {
            self.plugins.registry().unwrap()
        }

        pub(crate) fn run_out_of_memory(&self) {
            let title = Title {
                tmdb_id: 603,
                imdb_id: None,
                title: String::from("The Matrix"),
                original_title: None,
                year: None,
                seasons: None,
            };

            db_block_on(self.registry().find_title(&source(), &title)).unwrap_err();
        }
    }

    impl Drop for TestPlugin {
        fn drop(&mut self) {
            self.plugins.close();

            // The database may still be closing; the system cleans its temporary folder up anyway.
            drop(std::fs::remove_dir_all(&self.folder));
        }
    }

    fn source() -> SourceId {
        SourceId { plugin: PluginId::parse("com.example.films").unwrap(), source: String::from("hd") }
    }

    #[test]
    fn a_plugin_that_crashed_keeps_its_source() {
        let installed = TestPlugin::new("crashed");
        installed.run_out_of_memory();

        let has_source = installed.plugins.has_source(&source());

        assert!(has_source);
    }

    #[test]
    fn a_plugin_that_crashed_is_not_offered() {
        let installed = TestPlugin::new("not-offered");
        installed.run_out_of_memory();

        let has_sources = installed.plugins.has_sources();

        assert!(!has_sources);
    }

    #[test]
    fn a_plugin_that_was_turned_off_has_no_source() {
        let installed = TestPlugin::new("turned-off");
        let turn_off = Change::TurnOff(source().plugin);
        db_block_on(change(Arc::clone(installed.registry()), turn_off)).unwrap();

        let has_source = installed.plugins.has_source(&source());

        assert!(!has_source);
    }

    #[test]
    fn a_plugin_that_was_removed_has_no_source() {
        let installed = TestPlugin::new("removed");
        let remove = Change::Remove(source().plugin);
        db_block_on(change(Arc::clone(installed.registry()), remove)).unwrap();

        let has_source = installed.plugins.has_source(&source());

        assert!(!has_source);
    }
}
