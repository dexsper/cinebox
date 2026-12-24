//! Plugins from a link, and what cannot be seen from outside. The public API installs only over https, and the server
//! of these tests is on this machine.

mod damage;
mod stuck;

use std::time::{Duration, SystemTime};

use httpmock::MockServer;
use serde_json::json;
use tokio::time::{sleep, timeout};
use url::Url;

use super::*;
use crate::runtime::Target;
use crate::test_folder::TestFolder;

const LINK_PATH: &str = "/index.js";
const READ_ALL: &str = "return [settings, await storage.keys()]";
const POLL_PAUSE: Duration = Duration::from_millis(5);
const POLL_TIMEOUT: Duration = Duration::from_secs(30);

/// A plugin that runs the code it is called with: see [`script_call`].
#[derive(Clone, Copy)]
struct Script<'text> {
    id: &'text str,
    version: &'text str,

    /// A list in JavaScript.
    hosts: &'text str,

    /// What the plugin does while it loads.
    head: &'text str,
}

/// A registry with a server its plugins come from.
struct Setup {
    registry: Registry,

    server: MockServer,

    // After the registry, which has to be gone before it.
    folder: TestFolder,
}

impl Default for Script<'_> {
    fn default() -> Self {
        Self { id: "com.example.tv", version: "1.0.0", hosts: "['a.com', 'b.com']", head: "" }
    }
}

impl fmt::Display for Script<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { id, version, hosts, head } = self;

        write!(
            formatter,
            "import {{ definePlugin, language, settings, storage }} from 'cinebox';
             {head}
             export default definePlugin({{
                 id: '{id}', name: 'TV', version: '{version}', api: 1, hosts: {hosts},
                 settings: {{ token: {{ type: 'secret', title: 'Token' }} }},
                 extensions: {{ sections: {{ script: {{
                     title: 'Script', load: ({{ code }}) => eval(`(async () => {{ ${{code}} }})()`),
                 }} }} }},
             }});"
        )
    }
}

impl Setup {
    /// `test` has to differ from the names in the other tests.
    async fn new(test: &str) -> Self {
        Self::with_limits(test, Limits::default()).await
    }

    async fn with_limits(test: &str, limits: Limits) -> Self {
        let folder = TestFolder::new(&format!("registry-{test}"));
        let registry = open(folder.path(), limits).await.unwrap();

        Self { registry, server: MockServer::start_async().await, folder }
    }

    /// With the default [`Script`] installed from the link.
    async fn with_plugin(test: &str) -> Self {
        let setup = Self::new(test).await;
        setup.install_from_link().await;

        setup
    }

    async fn install_from_link(&self) {
        self.publish(Script::default()).await;

        let candidate = self.registry.look_at_link(&self.server.url(LINK_PATH)).await.unwrap();
        self.registry.install(candidate, OldData::Keep).await.unwrap();
    }

    /// Makes the link lead to `script`.
    async fn publish(&self, script: Script<'_>) {
        self.server.reset_async().await;

        let mock = self.server.mock_async(|when, then| {
            when.path(LINK_PATH);
            then.status(200).body(script.to_string());
        });

        mock.await;
    }

    async fn check(&self) -> Result<UpdateCheck, RegistryError> {
        self.registry.prepare_update(&plugin(), day(1)).await
    }

    async fn install_file(&self, script: Script<'_>) {
        let contents = script.to_string().into_bytes();
        let candidate = self.registry.look_at_file("index.js".to_owned(), contents).await.unwrap();
        self.registry.install(candidate, OldData::Keep).await.unwrap();
    }

    async fn fill_in(&self) {
        self.registry.set_setting(&plugin(), "token", "hunter2".into()).await.unwrap();
        self.run("await storage.set('list', [1])").await.unwrap();
    }

    async fn run(&self, code: &str) -> Result<Value, CallError> {
        self.registry.call(&plugin(), &script_call(code)).await
    }

    async fn wait_for_a_mark(&self) {
        wait_until("the start was never marked", || self.is_marked()).await;
    }

    async fn close_during_a_start(&self) {
        self.wait_for_a_mark().await;
        self.registry.close().await;
    }

    /// Whether some code of the plugin counts as starting.
    fn is_marked(&self) -> bool {
        !self.registry.inner.record(&plugin()).unwrap().starting.is_empty()
    }

    fn shown(&self) -> Installed {
        self.registry.plugin(&plugin()).unwrap()
    }

    fn version(&self) -> String {
        self.shown().manifest().version.to_string()
    }
}

async fn open(folder: &Path, limits: Limits) -> Result<Registry, RegistryError> {
    Registry::open_with(folder, NetConfig::direct(), Language::English, |_| Downloader::local(), limits).await
}

async fn wait_until(failure: &str, is_true: impl Fn() -> bool) {
    let truth = async {
        while !is_true() {
            sleep(POLL_PAUSE).await;
        }
    };

    timeout(POLL_TIMEOUT, truth).await.expect(failure);
}

fn plugin() -> PluginId {
    PluginId::parse(Script::default().id).unwrap()
}

/// Makes a [`Script`] run `code`, the body of an async function.
fn script_call(code: &str) -> Call {
    Call::new(Target::Load { section: "script".to_owned() }).option("code", code)
}

fn day(number: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_hours(24 * number)
}

#[tokio::test(flavor = "multi_thread")]
async fn new_hosts_wait_for_the_user_while_the_old_version_works() {
    let setup = Setup::with_plugin("new-hosts").await;
    setup.publish(Script { version: "1.1.0", hosts: "['b.com', 'c.com']", ..Script::default() }).await;

    assert_eq!(setup.check().await.unwrap(), UpdateCheck::NeedsConsent);
    assert!(matches!(setup.registry.apply_update(&plugin()).await, Err(RegistryError::NeedsConsent(_))));

    let new_hosts: Vec<String> = setup.shown().new_hosts().iter().map(ToString::to_string).collect();

    assert_eq!(new_hosts, ["c.com"]);
    assert_eq!(setup.version(), "1.0.0");
    assert_eq!(setup.run("return 1").await, Ok(json!(1)));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_the_user_agreed_to_is_installed_with_its_hosts() {
    let setup = Setup::with_plugin("consent").await;
    setup.publish(Script { version: "1.1.0", hosts: "['b.com', 'c.com']", ..Script::default() }).await;
    setup.check().await.unwrap();

    setup.registry.agree_to_update(&plugin(), setup.shown().update().unwrap()).await.unwrap();
    setup.registry.apply_update(&plugin()).await.unwrap();

    let shown = setup.shown();

    assert_eq!(setup.version(), "1.1.0");
    assert_eq!(shown.hosts(), shown.manifest().hosts);
    assert_eq!(setup.run("return 1").await, Ok(json!(1)));
}

#[tokio::test(flavor = "multi_thread")]
async fn consent_to_one_manifest_does_not_count_for_another_of_the_same_code() {
    let setup = Setup::with_plugin("other-manifest").await;
    let update = Script { version: "1.1.0", hosts: "language === 'ru' ? ['*'] : ['c.com']", ..Script::default() };
    setup.publish(update).await;
    setup.check().await.unwrap();
    let seen = setup.shown().update().unwrap().clone();

    // The update is described anew once the link has led to the installed code in between.
    setup.publish(Script::default()).await;
    setup.check().await.unwrap();
    setup.registry.set_language(Language::Russian);
    setup.publish(update).await;
    setup.check().await.unwrap();

    let agreed = setup.registry.agree_to_update(&plugin(), &seen).await;

    assert!(matches!(agreed, Err(RegistryError::Outdated(_))), "{agreed:?}");
    assert!(matches!(setup.registry.apply_update(&plugin()).await, Err(RegistryError::NeedsConsent(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn updates_without_new_hosts_need_nobody_and_keep_the_data() {
    let setup = Setup::with_plugin("same-hosts").await;
    setup.fill_in().await;

    for (version, hosts) in [("1.1.0", "['b.com', 'a.com']"), ("1.2.0", "['a.com']")] {
        setup.publish(Script { version, hosts, ..Script::default() }).await;

        assert_eq!(setup.check().await.unwrap(), UpdateCheck::Ready, "{version}");

        setup.registry.apply_update(&plugin()).await.unwrap();

        assert_eq!(setup.version(), version);
        assert_eq!(setup.run(READ_ALL).await, Ok(json!([{ "token": "hunter2" }, ["list"]])));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_right_after_an_update_is_answered_by_the_new_version() {
    let setup = Setup::with_plugin("right-after").await;
    setup.run("return 1").await.unwrap();
    setup.publish(Script { version: "1.1.0", head: "const build = 2;", ..Script::default() }).await;
    setup.check().await.unwrap();

    // The first step of an update. The old version is told to stop only with the next one.
    let plugin = plugin();
    let first_step = setup.registry.inner.ledger.change_record(&plugin, |record| {
        let update = record.update.take().unwrap();
        record.replace(update.hash, update.manifest);

        Ok(())
    });
    first_step.await.unwrap();

    assert_eq!(setup.run("return build").await, Ok(json!(2)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lower_version_is_not_installed_by_itself() {
    let setup = Setup::with_plugin("lower").await;
    setup.publish(Script { version: "0.9.0", ..Script::default() }).await;

    assert_eq!(setup.check().await.unwrap(), UpdateCheck::Older("0.9.0".parse().unwrap()));
    assert!(matches!(setup.registry.apply_update(&plugin()).await, Err(RegistryError::NoUpdate(_))));
    assert_eq!(setup.version(), "1.0.0");
}

#[tokio::test(flavor = "multi_thread")]
async fn other_code_under_the_same_version_waits_for_the_user() {
    let setup = Setup::with_plugin("same-version").await;
    setup.publish(Script { head: "// Not the code from before.", ..Script::default() }).await;

    assert_eq!(setup.check().await.unwrap(), UpdateCheck::NeedsConsent);
    assert!(matches!(setup.registry.apply_update(&plugin()).await, Err(RegistryError::NeedsConsent(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_that_does_not_start_is_not_tried_again() {
    let setup = Setup::with_plugin("refused").await;
    setup.publish(Script { version: "1.1.0", head: "throw new Error('out of order');", ..Script::default() }).await;

    let first = setup.check().await;
    let second = setup.check().await;

    assert!(matches!(first, Err(RegistryError::Look(LookError::DoesNotStart(_)))), "{first:?}");
    assert_eq!(second.unwrap(), UpdateCheck::Refused);
    assert!(matches!(setup.shown().refused_update().unwrap().reason(), StopReason::Failed(_)));
    assert_eq!(setup.run("return 1").await, Ok(json!(1)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_that_leads_to_another_plugin_updates_nothing() {
    let setup = Setup::with_plugin("other-plugin").await;
    setup.publish(Script { id: "com.example.bank", version: "2.0.0", ..Script::default() }).await;

    let check = setup.check().await;

    assert!(matches!(check, Err(RegistryError::Look(LookError::OtherPlugin(_)))), "{check:?}");
    assert_eq!(setup.registry.installed().len(), 1);
    assert_eq!(setup.version(), "1.0.0");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_id_from_another_source_starts_empty() {
    let setup = Setup::with_plugin("other-source").await;
    setup.fill_in().await;

    let contents = Script { version: "2.0.0", ..Script::default() }.to_string().into_bytes();
    let candidate = setup.registry.look_at_file("index.js".to_owned(), contents).await.unwrap();

    assert_eq!(*candidate.relation(), Relation::OtherSource { from: setup.shown().source().clone() });
    assert_eq!(candidate.new_hosts(), candidate.manifest().hosts);

    setup.registry.install(candidate, OldData::Keep).await.unwrap();

    assert_eq!(setup.run(READ_ALL).await, Ok(json!([{}, []])));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_is_asked_once_a_day() {
    let setup = Setup::with_plugin("daily").await;

    assert_eq!(setup.registry.due_updates(day(1)), [plugin()]);
    assert_eq!(setup.check().await.unwrap(), UpdateCheck::UpToDate);
    assert_eq!(setup.registry.due_updates(day(2) - Duration::from_secs(1)), []);
    assert_eq!(setup.registry.due_updates(day(2)), [plugin()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_does_not_answer_is_asked_again_the_same_day() {
    let setup = Setup::with_plugin("silent").await;
    let plugin = plugin();

    // Nothing listens on the first port.
    let moved = setup.registry.inner.ledger.change_record(&plugin, |record| {
        record.source = InstallSource::Link(Url::parse("http://127.0.0.1:1/index.js").unwrap());

        Ok(())
    });

    moved.await.unwrap();

    assert!(matches!(setup.check().await, Err(RegistryError::Look(LookError::Build(_)))));
    assert_eq!(setup.registry.due_updates(day(1)), [plugin]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_was_called_off_leaves_no_mark() {
    let setup = Setup::new("called-off").await;
    let head = "if (settings.token) await new Promise(() => {});";
    setup.install_file(Script { head, ..Script::default() }).await;
    setup.registry.set_setting(&plugin(), "token", "hunter2".into()).await.unwrap();

    let (answer, ()) = futures_util::join!(setup.run("return 1"), setup.close_during_a_start());

    assert_eq!(answer, Err(CallError::Stopped(StopReason::Closed)));
    assert!(!setup.is_marked());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_look_at_an_update_that_outlives_the_registry_leaves_no_mark() {
    let setup = Setup::with_plugin("late-look").await;
    let head = "await new Promise((done) => setTimeout(done, 2_000));";
    setup.publish(Script { version: "1.1.0", head, ..Script::default() }).await;

    let is_marked_after_close = async {
        setup.close_during_a_start().await;

        setup.is_marked()
    };

    let (check, is_marked) = futures_util::join!(setup.check(), is_marked_after_close);

    assert_eq!(check.unwrap(), UpdateCheck::Ready);
    assert!(!is_marked);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_that_waits_for_its_turn_has_no_mark() {
    let setup = Setup::with_plugin("turn").await;
    setup.publish(Script { version: "1.1.0", ..Script::default() }).await;
    let look_at_another = setup.registry.inner.living.look_permit().await.unwrap();

    let is_marked_while_waiting = async {
        wait_until("the update was never downloaded", || setup.registry.due_updates(day(1)).is_empty()).await;
        sleep(Duration::from_millis(200)).await;
        let is_marked = setup.is_marked();
        drop(look_at_another);

        is_marked
    };

    let (check, is_marked) = futures_util::join!(setup.check(), is_marked_while_waiting);

    assert_eq!(check.unwrap(), UpdateCheck::Ready);
    assert!(!is_marked);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_never_stops_writing_leaves_nothing_to_the_next_one_with_its_id() {
    let setup = Setup::with_plugin("late-writes").await;
    let endless_writes = "let count = 0;
                          setInterval(() => { storage.set(`late${count++}`, 1).catch(() => {}); }, 1);";
    setup.run(endless_writes).await.unwrap();
    sleep(Duration::from_millis(50)).await;

    setup.install_file(Script { version: "2.0.0", ..Script::default() }).await;
    sleep(Duration::from_millis(50)).await;

    assert_eq!(setup.run(READ_ALL).await, Ok(json!([{}, []])));
}

/// Five plugins, none of which runs yet.
async fn five_plugins(setup: &Setup) -> Vec<PluginId> {
    let ids: Vec<String> = (0..5).map(|number| format!("com.example.tv{number}")).collect();

    for id in &ids {
        setup.install_file(Script { id, ..Script::default() }).await;
    }

    ids.iter().map(|id| PluginId::parse(id).unwrap()).collect()
}

async fn call_all(setup: &Setup, plugins: &[PluginId]) {
    for plugin in plugins {
        assert_eq!(setup.registry.call(plugin, &script_call("return 1")).await, Ok(json!(1)));
    }
}

fn running(setup: &Setup) -> Vec<PluginId> {
    let mut running = setup.registry.inner.living.plugins();
    running.sort_unstable();

    running
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fifth_plugin_takes_the_place_of_the_one_idle_the_longest() {
    let setup = Setup::new("fifth").await;
    let plugins = five_plugins(&setup).await;
    let (first, last) = (&plugins[..1], &plugins[4..]);

    call_all(&setup, &plugins[..4]).await;
    call_all(&setup, first).await;
    call_all(&setup, last).await;

    assert_eq!(running(&setup), [first, &plugins[2..]].concat());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_is_idle_only_since_the_end_of_its_last_call() {
    let setup = Setup::new("long-call").await;
    let plugins = five_plugins(&setup).await;
    let long_call = script_call("return new Promise((done) => setTimeout(done, 1_500, 1))");

    let short_calls = async {
        // The long call has to come first.
        wait_until("the long call never began", || !running(&setup).is_empty()).await;
        call_all(&setup, &plugins[1..4]).await;
    };

    let (answer, ()) = futures_util::join!(setup.registry.call(&plugins[0], &long_call), short_calls);
    call_all(&setup, &plugins[4..]).await;

    assert_eq!(answer, Ok(json!(1)));
    assert_eq!(running(&setup), [&plugins[..1], &plugins[2..]].concat());
}
