//! What the registry keeps on disk, what it erases, and what it never touches.

use std::fs;

use cinebox_plugins::{CallError, OldData, RecordsError, RegistryError, SourceId};
use serde_json::json;

use crate::support::{
    DataFolder, READ_ALL, Script, fill_in, install, install_section, is_in_database, look, run, script_id, shown,
};

/// Why the registry does not open with `records`. They and the code of the installed plugin have to outlive that.
async fn refusal_of(test: &str, records: &str) -> RegistryError {
    let folder = DataFolder::new(test);
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    drop(registry);

    let code_before = folder.code_folders();
    fs::write(folder.path("plugins.json"), records).unwrap();

    let error = folder.try_open().await.unwrap_err();

    assert_eq!(fs::read_to_string(folder.path("plugins.json")).unwrap(), records);
    assert_eq!(folder.code_folders(), code_before);

    error
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_that_is_off_answers_nothing_and_keeps_its_data() {
    let folder = DataFolder::new("off");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    fill_in(&registry).await;

    registry.turn_off(&script_id()).await.unwrap();

    assert_eq!(run(&registry, READ_ALL).await, Err(CallError::Unavailable));

    registry.turn_on(&script_id()).await.unwrap();

    assert_eq!(run(&registry, READ_ALL).await, Ok(json!([{ "token": "hunter2" }, ["list"]])));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_plugin_leaves_nothing_behind() {
    let folder = DataFolder::new("removed");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    fill_in(&registry).await;

    assert!(is_in_database(&folder, "a stored text"));

    registry.remove(&script_id()).await.unwrap();

    assert_eq!(registry.installed(), []);
    assert!(!is_in_database(&folder, "a stored text"));
    assert_eq!(run(&registry, READ_ALL).await, Err(CallError::Unavailable));
    assert!(!folder.path("plugins/com.example.tv").exists());
    assert!(!fs::read_to_string(folder.path("plugins.json")).unwrap().contains("hunter2"));

    install(&registry, Script::default()).await;

    assert_eq!(run(&registry, READ_ALL).await, Ok(json!([{}, []])));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_note_of_the_last_source_does_not_outlive_the_plugin() {
    let folder = DataFolder::new("late-last-source");
    let registry = install_section(&folder, "load: () => ({ items: [] })").await;
    let source = SourceId { plugin: script_id(), source: "hd".to_owned() };
    registry.remove(&script_id()).await.unwrap();

    registry.set_last_source("movie:603", &source).await.unwrap();

    assert_eq!(registry.last_source("movie:603").await.unwrap(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_note_of_the_last_source_does_not_go_to_a_plugin_without_that_source() {
    let folder = DataFolder::new("late-other-source");
    let registry = install_section(&folder, "load: () => ({ items: [] })").await;
    let source = SourceId { plugin: script_id(), source: "hd".to_owned() };
    registry.remove(&script_id()).await.unwrap();
    install(&registry, Script::default()).await;

    registry.set_last_source("movie:603", &source).await.unwrap();

    assert_eq!(registry.last_source("movie:603").await.unwrap(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn other_files_of_the_app_stay_byte_for_byte() {
    let folder = DataFolder::new("other-files");
    let others = [("settings.json", "{\r\n  \"tmdb_key\" : 1 }\n"), ("cinebox.sqlite", "SQLite format 3\0 and more")];

    for (name, contents) in others {
        fs::write(folder.path(name), contents).unwrap();
    }

    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    fill_in(&registry).await;
    registry.remove(&script_id()).await.unwrap();
    registry.close().await;

    for (name, contents) in others {
        assert_eq!(fs::read(folder.path(name)).unwrap(), contents.as_bytes(), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_records_are_left_alone_with_the_code() {
    let error = refusal_of("damaged", r#"{ "format": 1, "plug"#).await;

    assert!(matches!(error, RegistryError::Records(RecordsError::Damaged { .. })), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn records_of_a_newer_cinebox_are_left_alone_with_the_code() {
    let error = refusal_of("newer", r#"{ "format": 2, "plugins": [] }"#).await;

    assert!(matches!(error, RegistryError::Records(RecordsError::Newer { .. })), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn everything_is_there_after_a_restart() {
    let folder = DataFolder::new("restart");
    let before_restart = folder.open().await;
    install(&before_restart, Script { fields: "hosts: ['a.com']", ..Script::default() }).await;
    fill_in(&before_restart).await;
    let before = shown(&before_restart);
    before_restart.close().await;
    drop(before_restart);

    let registry = folder.open().await;

    assert_eq!(shown(&registry), before);
    assert_eq!(run(&registry, READ_ALL).await, Ok(json!([{ "token": "hunter2" }, ["list"]])));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_an_unknown_author_can_start_empty() {
    let folder = DataFolder::new("erased");
    let registry = folder.open().await;
    install(&registry, Script { fields: "hosts: ['a.com']", ..Script::default() }).await;
    fill_in(&registry).await;

    let script = Script { version: "9.0.0", fields: "hosts: ['evil.com']", ..Script::default() };
    let candidate = look(&registry, &script.to_string()).await.unwrap();

    assert!(candidate.has_unknown_author());

    registry.install(candidate, OldData::Erase).await.unwrap();

    assert_eq!(run(&registry, READ_ALL).await, Ok(json!([{}, []])));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_belongs_to_one_registry_at_a_time() {
    let folder = DataFolder::new("in-use");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    let records = fs::read(folder.path("plugins.json")).unwrap();

    let second = folder.try_open().await;

    assert!(matches!(second, Err(RegistryError::InUse(_))), "{second:?}");
    assert_eq!(fs::read(folder.path("plugins.json")).unwrap(), records);

    drop(registry);

    assert_eq!(folder.open().await.installed().len(), 1);
}
