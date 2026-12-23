//! Plugins that do not start, hang, or turn out to be something else than the user agreed to.

use std::fs;

use cinebox_plugins::{CallError, OldData, Relation, StopReason};
use serde_json::{Value, json};

use crate::support::{DataFolder, READ_ALL, Script, fill_in, install, look, run, script_id, shown};

/// Fails once the user has filled in the token, so not yet at the first look.
const BROKEN_HEAD: &str = "if (settings.token) throw new Error('out of order');";

impl DataFolder {
    /// Changes the stored code of the only version there is.
    fn edit_code(&self, edit: impl FnOnce(&mut Value)) {
        let file = self.code_folders()[0].join("bundle.json");
        let mut bundle = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        edit(&mut bundle);
        fs::write(file, bundle.to_string()).unwrap();
    }

    fn stored_code(&self) -> Value {
        serde_json::from_slice(&fs::read(self.code_folders()[0].join("bundle.json")).unwrap()).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_does_not_load_gives_way_to_the_one_before() {
    let folder = DataFolder::new("rollback");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    registry.set_setting(&script_id(), "token", "hunter2".into()).await.unwrap();
    run(&registry, "await storage.set('list', [1])").await.unwrap();
    install(&registry, Script { version: "2.0.0", head: BROKEN_HEAD, ..Script::default() }).await;

    let answer = run(&registry, "return [version, settings.token, await storage.get('list')]").await;

    assert_eq!(answer, Ok(json!(["1.0.0", "hunter2", [1]])));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_cleared_before_a_rollback_stays_cleared() {
    let folder = DataFolder::new("rollback-secret");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    fill_in(&registry).await;
    registry.set_setting(&script_id(), "isWild", true.into()).await.unwrap();
    let head = "if (settings.isWild) throw new Error('out of order');";
    install(&registry, Script { version: "2.0.0", head, ..Script::default() }).await;

    registry.set_setting(&script_id(), "token", "".into()).await.unwrap();

    assert_eq!(run(&registry, "return [version, settings]").await, Ok(json!(["1.0.0", { "isWild": true }])));
    assert_eq!(shown(&registry).setting("token"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lower_version_picked_by_hand_takes_over_the_data() {
    let folder = DataFolder::new("downgrade");
    let registry = folder.open().await;
    install(&registry, Script { version: "2.0.0", ..Script::default() }).await;
    fill_in(&registry).await;

    let older = look(&registry, &Script::default().to_string()).await.unwrap();

    assert_eq!(*older.relation(), Relation::Downgrade { from: "2.0.0".parse().unwrap() });

    registry.install(older, OldData::Keep).await.unwrap();

    assert_eq!(shown(&registry).manifest().version.to_string(), "1.0.0");
    assert_eq!(run(&registry, READ_ALL).await, Ok(json!([{ "token": "hunter2" }, ["list"]])));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_installed_again_by_hand_turns_the_plugin_on() {
    let folder = DataFolder::new("reinstall");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    registry.set_setting(&script_id(), "token", "hunter2".into()).await.unwrap();
    install(&registry, Script { version: "2.0.0", head: BROKEN_HEAD, ..Script::default() }).await;
    run(&registry, "").await.unwrap();
    registry.turn_off(&script_id()).await.unwrap();

    let same = look(&registry, &Script::default().to_string()).await.unwrap();

    assert!(shown(&registry).refused_update().is_some());
    assert_eq!(*same.relation(), Relation::SameVersion);

    registry.install(same, OldData::Keep).await.unwrap();
    let plugin = shown(&registry);

    assert_eq!((plugin.is_on(), plugin.refused_update()), (true, None));
    assert_eq!(run(&registry, "return settings.token").await, Ok(json!("hunter2")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_has_started_leaves_no_code_of_the_one_before() {
    let folder = DataFolder::new("old-code");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    install(&registry, Script { version: "2.0.0", ..Script::default() }).await;

    assert_eq!(folder.code_folders().len(), 2);
    assert_eq!(run(&registry, "return version").await, Ok(json!("2.0.0")));
    assert_eq!(folder.code_folders().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn code_that_was_changed_on_disk_does_not_run() {
    let folder = DataFolder::new("changed-code");
    let before_change = folder.open().await;
    install(&before_change, Script::default()).await;
    drop(before_change);
    folder.edit_code(|bundle| bundle["files"]["index.js"]["source"] = json!("// Something else."));

    let registry = folder.open().await;

    assert_eq!(run(&registry, "return 1").await, Err(CallError::Stopped(StopReason::Damaged)));
    assert_eq!(shown(&registry).stop_reason(), Some(&StopReason::Damaged));
}

#[tokio::test(flavor = "multi_thread")]
async fn code_that_is_gone_from_the_disk_is_told_from_a_failure() {
    let folder = DataFolder::new("missing-code");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    fs::remove_file(folder.code_folders()[0].join("bundle.json")).unwrap();

    assert_eq!(run(&registry, "return 1").await, Err(CallError::Stopped(StopReason::Damaged)));
}

#[tokio::test(flavor = "multi_thread")]
async fn compiled_code_that_is_damaged_or_old_is_compiled_again() {
    let folder = DataFolder::new("compiled-again");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    let fresh = folder.stored_code();
    let damage = |bundle: &mut Value| bundle["files"]["index.js"]["module"]["code"] = json!("globalThis.isDamaged = 1");
    let make_old = |bundle: &mut Value| bundle["format"] = json!(0);

    for edit in [damage as fn(&mut Value), make_old] {
        folder.edit_code(edit);

        assert_eq!(run(&registry, "return globalThis.isDamaged ?? 0").await, Ok(json!(0)));
        assert_eq!(folder.stored_code(), fresh);

        registry.turn_off(&script_id()).await.unwrap();
        registry.turn_on(&script_id()).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reason_of_a_rollback_is_kept() {
    let folder = DataFolder::new("rollback-reason");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    registry.set_setting(&script_id(), "token", "hunter2".into()).await.unwrap();
    install(&registry, Script { version: "2.0.0", head: BROKEN_HEAD, ..Script::default() }).await;
    run(&registry, "").await.unwrap();
    drop(registry);

    let plugin = shown(&folder.open().await);
    let refused = plugin.refused_update().unwrap();

    assert_eq!(plugin.manifest().version.to_string(), "1.0.0");
    assert_eq!(refused.version().unwrap().to_string(), "2.0.0");
    assert!(refused.reason().to_string().starts_with("the plugin cannot start: Error: out of order (index.js:"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_was_starting_when_the_app_went_down_is_off() {
    let folder = DataFolder::new("crash-mark");
    let before_crash = folder.open().await;
    install(&before_crash, Script::default()).await;
    drop(before_crash);

    let mut records: Value = serde_json::from_slice(&fs::read(folder.path("plugins.json")).unwrap()).unwrap();
    let record = &mut records["plugins"]["com.example.tv"];
    record["starting"] = json!([record["current"]["hash"]]);
    fs::write(folder.path("plugins.json"), records.to_string()).unwrap();

    let registry = folder.open().await;
    let plugin = shown(&registry);

    assert_eq!((plugin.is_on(), plugin.stop_reason()), (false, Some(&StopReason::AppCrashed)));
    assert_eq!(run(&registry, "").await, Err(CallError::Unavailable));

    registry.turn_on(&script_id()).await.unwrap();

    assert_eq!(run(&registry, "return 1").await, Ok(json!(1)));
}

#[tokio::test(flavor = "multi_thread")]
async fn code_that_asks_for_other_hosts_than_agreed_is_stopped() {
    let folder = DataFolder::new("changed-hosts");
    let registry = folder.open().await;
    let fields = "hosts: settings.isWild ? ['a.com', 'evil.com'] : ['a.com']";
    install(&registry, Script { fields, ..Script::default() }).await;
    registry.set_setting(&script_id(), "isWild", true.into()).await.unwrap();

    assert_eq!(run(&registry, "return 1").await, Err(CallError::Stopped(StopReason::Changed)));
    assert_eq!(shown(&registry).stop_reason(), Some(&StopReason::Changed));
}

#[tokio::test(flavor = "multi_thread")]
async fn code_that_takes_another_id_than_agreed_is_stopped() {
    let folder = DataFolder::new("changed-id");
    let registry = folder.open().await;
    let fields = "...(settings.isWild && { id: 'com.example.bank' })";
    install(&registry, Script { fields, ..Script::default() }).await;
    registry.set_setting(&script_id(), "isWild", true.into()).await.unwrap();

    assert_eq!(run(&registry, "return 1").await, Err(CallError::Stopped(StopReason::Changed)));
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_starts_once_the_registry_is_closed() {
    let folder = DataFolder::new("closed");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;

    registry.close().await;

    assert_eq!(run(&registry, "return 1").await, Err(CallError::Stopped(StopReason::Closed)));
    assert_eq!(shown(&registry).stop_reason(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_hung_stays_stopped_until_it_is_turned_off_and_on() {
    let folder = DataFolder::new("hung");
    let registry = folder.open().await;
    let hung = Err(CallError::Stopped(StopReason::Hung));
    install(&registry, Script::default()).await;
    run(&registry, "await storage.set('list', [1])").await.unwrap();

    assert_eq!(run(&registry, "while (true) {}").await, hung);
    assert_eq!(run(&registry, "return 1").await, hung);
    assert_eq!(shown(&registry).stop_reason(), Some(&StopReason::Hung));

    registry.turn_off(&script_id()).await.unwrap();
    registry.turn_on(&script_id()).await.unwrap();

    assert_eq!(shown(&registry).stop_reason(), None);
    assert_eq!(run(&registry, "return storage.get('list')").await, Ok(json!([1])));
}
