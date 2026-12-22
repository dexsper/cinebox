//! Which requests of plugins take the system proxy.

use std::env;
use std::error::Error;
use std::process::Command;
use std::time::Duration;

use cinebox_net::{NetConfig, Reach, send_guarded};
use httpmock::MockServer;
use reqwest::{Method, Request};

/// Set only in the second process: the address that stands for a device of the user.
const DEVICE: &str = "CINEBOX_TEST_DEVICE";

const TIMEOUT: Duration = Duration::from_secs(5);

fn answering(text: &str) -> MockServer {
    let server = MockServer::start();

    server.mock(|_, then| {
        then.status(200).body(text);
    });

    server
}

async fn answer(url: &str, reach: Reach) -> Result<String, Box<dyn Error>> {
    let net = NetConfig { use_system_proxy: true, ..NetConfig::direct() };
    let request = Request::new(Method::GET, url.parse()?);
    let response = send_guarded(&net, TIMEOUT, request, reach).await?;

    Ok(response.text().await?)
}

#[tokio::test]
async fn only_requests_to_the_internet_take_the_proxy() {
    if let Ok(device) = env::var(DEVICE) {
        assert_eq!(answer("http://example.com/", Reach::Internet).await.unwrap(), "proxy");
        assert_eq!(answer(&device, Reach::Anywhere).await.unwrap(), "device");

        return;
    }

    let (proxy, device) = (answering("proxy"), answering("device"));

    // The environment of this process belongs to all of its tests, so another one gets the proxy.
    let mut second_process = Command::new(env::current_exe().unwrap());

    for name in ["HTTPS_PROXY", "https_proxy", "http_proxy", "ALL_PROXY", "all_proxy", "no_proxy"] {
        second_process.env_remove(name);
    }

    second_process.env("HTTP_PROXY", proxy.base_url()).env("NO_PROXY", "nothing.invalid");
    second_process.env(DEVICE, device.base_url());

    let output = second_process.output().unwrap();

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
}
