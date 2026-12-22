//! What the first look at a plugin refuses, and how it is told.

use cinebox_plugins::{BuildError, LookError, ManifestError, OldData, PackageError, RegistryError};

use crate::support::{DataFolder, Script, archive, install, look, shown};

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_for_a_newer_api_asks_for_a_newer_cinebox() {
    let folder = DataFolder::new("newer-api");
    let registry = folder.open().await;
    let lines = [
        "import { brandNew, definePlugin } from 'cinebox';",
        "export default definePlugin({ id: 'com.example.tv', api: 2, name: brandNew() });",
    ];

    let error = look(&registry, &lines.join("\n")).await.unwrap_err();

    assert!(matches!(error, LookError::Build(BuildError::Manifest(ManifestError::NewerApi(2)))));
    assert_eq!(error.to_string(), "the plugin needs a newer Cinebox (plugin api 2)");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_typo_is_told_with_its_place_and_the_right_name() {
    let folder = DataFolder::new("typo");
    let registry = folder.open().await;
    let lines = [
        "import { definePlugin } from 'cinebox';",
        "export default definePlugin({",
        "  id: 'com.example.tv', api: 1, name: 'TV', version: '1.0.0',",
        "  hots: ['a.com'],",
        "});",
    ];

    let error = look(&registry, &lines.join("\n")).await.unwrap_err();
    let expected = "the manifest has mistakes: index.js:4:3: unknown field `hots`, did you mean `hosts`?";

    assert_eq!(error.to_string(), expected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manifest_of_any_size_is_not_stored() {
    let folder = DataFolder::new("big-manifest");
    let registry = folder.open().await;
    let script = Script { fields: "['x'.repeat(5e6)]: 1", ..Script::default() };

    let error = look(&registry, &script.to_string()).await.unwrap_err();

    assert!(matches!(error, LookError::Build(BuildError::Manifest(ManifestError::TooBig))), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_name_is_cut_in_the_warnings() {
    let folder = DataFolder::new("long-name");
    let registry = folder.open().await;
    let script = Script { fields: "['x'.repeat(1e5)]: 1", ..Script::default() };

    let candidate = look(&registry, &script.to_string()).await.unwrap();
    let warnings: Vec<String> = candidate.manifest().warnings.iter().map(ToString::to_string).collect();

    assert_eq!(warnings, [format!("index.js:4:42: unknown field `{}...`", "x".repeat(200))]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_archive_cannot_reach_out_of_its_folder() {
    let folder = DataFolder::new("zip-escape");
    let registry = folder.open().await;
    let script = Script::default().to_string();
    let contents = archive([("index.js", script.as_str()), ("../../settings.json", "{}"), ("../lib.js", "")]);

    let error = registry.look_at_file("tv.zip".to_owned(), contents).await.unwrap_err();

    assert!(matches!(error, LookError::Build(BuildError::Package(PackageError::Escapes(_)))), "{error}");
    assert!(!folder.path("settings.json").exists() && !folder.path("plugins").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_look_from_before_another_installation_is_refused() {
    let folder = DataFolder::new("outdated");
    let registry = folder.open().await;
    let seen = look(&registry, &Script::default().to_string()).await.unwrap();
    install(&registry, Script { version: "2.0.0", ..Script::default() }).await;

    let refused = registry.install(seen, OldData::Keep).await;

    assert!(matches!(refused, Err(RegistryError::Outdated(_))), "{refused:?}");
    assert_eq!(shown(&registry).manifest().version.to_string(), "2.0.0");
}
