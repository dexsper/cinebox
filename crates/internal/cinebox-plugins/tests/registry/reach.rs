//! What a plugin that runs is told, and where it can go.

use cinebox_plugins::{Language, Registry};
use httpmock::MockServer;
use serde_json::json;

use crate::support::{DataFolder, Script, install, run, script_id, serve, shown};

/// What a request of the plugin ends with: the text of the answer, or the message of the error.
async fn fetched(registry: &Registry, url: &str) -> String {
    let code = format!("return fetch('{url}').then((response) => response.text(), (error) => error.message)");

    run(registry, &code).await.unwrap().as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_reach_a_plugin_that_runs() {
    let folder = DataFolder::new("settings");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;

    assert_eq!(run(&registry, "globalThis.isSame = true; return settings").await, Ok(json!({})));

    registry.set_setting(&script_id(), "token", "hunter2".into()).await.unwrap();
    registry.set_setting(&script_id(), "isWild", true.into()).await.unwrap();

    let told = json!([{ "token": "hunter2", "isWild": true }, true]);

    assert_eq!(run(&registry, "return [settings, globalThis.isSame]").await, Ok(told));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_language_reaches_a_plugin_that_runs() {
    let folder = DataFolder::new("language");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;

    assert_eq!(run(&registry, "return language").await, Ok(json!("en")));

    registry.set_language(Language::Ukrainian);

    assert_eq!(run(&registry, "return language").await, Ok(json!("uk")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_secret_does_not_come_out_in_errors() {
    let folder = DataFolder::new("secret");
    let registry = folder.open().await;
    install(&registry, Script::default()).await;
    registry.set_setting(&script_id(), "token", "hunter2".into()).await.unwrap();

    let error = run(&registry, "throw new Error(`no access for ${settings.token}`)").await.unwrap_err();

    assert!(error.to_string().starts_with("Error: no access for *** (index.js:"));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_agreed_hosts_are_reached() {
    let folder = DataFolder::new("hosts");
    let registry = folder.open().await;
    install(&registry, Script { fields: "hosts: ['a.example']", ..Script::default() }).await;

    assert_eq!(fetched(&registry, "https://b.example/").await, "b.example is not in the plugin's `hosts`");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_in_the_settings_opens_its_own_host_and_port() {
    let folder = DataFolder::new("own-server");
    let registry = folder.open().await;
    let (own, neighbour) = (serve("/", "own").await, serve("/", "neighbour").await);
    install(&registry, Script::default()).await;

    assert!(fetched(&registry, &own.base_url()).await.contains("is not in the plugin's `hosts`"));

    registry.set_setting(&script_id(), "server", own.url("/any/path").into()).await.unwrap();

    assert_eq!(fetched(&registry, &own.base_url()).await, "own");
    assert!(fetched(&registry, &neighbour.base_url()).await.contains("is not in the plugin's `hosts`"));

    let other_name = format!("http://localhost:{}/", own.port());

    assert!(fetched(&registry, &other_name).await.contains("is not in the plugin's `hosts`"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_cannot_turn_an_option_into_an_address() {
    let folder = DataFolder::new("option");
    let registry = folder.open().await;
    let router = serve("/", "router").await;
    let option = format!("{{ id: '{}', title: 'HD' }}", router.base_url());
    let fields = format!("settings: {{ server: {{ type: 'select', title: 'Quality', options: [{option}] }} }}");
    install(&registry, Script { fields: &fields, ..Script::default() }).await;
    registry.set_setting(&script_id(), "server", router.base_url().into()).await.unwrap();

    install(&registry, Script { version: "1.1.0", ..Script::default() }).await;

    assert_eq!(shown(&registry).setting("server"), None);
    assert!(fetched(&registry, &router.base_url()).await.contains("is not in the plugin's `hosts`"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_redirect_into_the_local_network_is_refused() {
    let folder = DataFolder::new("redirect");
    let registry = folder.open().await;
    let (own, neighbour) = (MockServer::start_async().await, serve("/", "neighbour").await);
    let redirect = own.mock_async(|when, then| {
        when.path("/away");
        then.status(302).header("location", neighbour.base_url());
    });

    redirect.await;
    install(&registry, Script { fields: "hosts: ['*']", ..Script::default() }).await;
    registry.set_setting(&script_id(), "server", own.base_url().into()).await.unwrap();

    assert_eq!(fetched(&registry, &own.url("/away")).await, "127.0.0.1 is not a public address");
}
