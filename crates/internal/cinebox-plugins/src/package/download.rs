//! Downloads the files of a plugin from the link the user gave.

use std::time::Duration;

use cinebox_net::{GuardedError, NetConfig, Reach, send_guarded};
use futures_util::StreamExt;
use reqwest::header::LOCATION;
use reqwest::{Method, Request, Response, StatusCode};
use url::Url;

use super::{MAX_SOURCE_BYTES, PackageError, source_text};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const FILE_TIMEOUT: Duration = Duration::from_mins(1);
const MAX_REDIRECTS: usize = 5;

#[derive(Debug, Clone)]
pub(crate) struct Downloader {
    net: NetConfig,
    reach: Reach,
    scheme: &'static str,
}

pub(super) struct Answer {
    /// Where the redirects ended.
    pub(super) url: Url,

    pub(super) bytes: Vec<u8>,
}

/// The folder an `index` was downloaded from.
pub(crate) struct Remote {
    pub(super) downloader: Downloader,

    pub(super) index_url: Url,

    /// Path of the `index`, whose `text` is there already.
    pub(super) index: String,

    pub(super) text: String,
}

impl Downloader {
    pub(crate) fn new(net: NetConfig) -> Self {
        Self { net, reach: Reach::Internet, scheme: "https" }
    }

    /// Reaches the test's own server.
    #[cfg(test)]
    pub(crate) fn local() -> Self {
        Self { net: NetConfig::direct(), reach: Reach::Anywhere, scheme: "http" }
    }

    pub(super) async fn get(&self, url: &Url, max_bytes: usize) -> Result<Answer, PackageError> {
        let answer = tokio::time::timeout(FILE_TIMEOUT, self.follow(url, max_bytes)).await;

        answer.unwrap_or(Err(PackageError::TimedOut))
    }

    async fn follow(&self, url: &Url, max_bytes: usize) -> Result<Answer, PackageError> {
        let mut url = url.clone();

        for _ in 0..=MAX_REDIRECTS {
            // Every hop: one over plain http would let anybody on the way replace the code.
            if url.scheme() != self.scheme {
                return Err(PackageError::NotHttps);
            }

            let request = Request::new(Method::GET, url.clone());
            let sent = send_guarded(&self.net, CONNECT_TIMEOUT, request, self.reach).await;
            let response = sent.map_err(PackageError::Download)?;
            let status = response.status();

            if status.is_success() {
                return Ok(Answer { url, bytes: read_body(response, max_bytes).await? });
            }

            let Some(next) = redirect_target(&url, &response) else {
                return Err(PackageError::Status { status: status.as_u16(), file: file_name(&url).to_owned() });
            };

            url = next;
        }

        Err(PackageError::TooManyRedirects)
    }
}

impl Remote {
    pub(super) async fn read(&self, paths: &[String]) -> Result<Option<(String, String)>, PackageError> {
        for path in paths {
            if *path == self.index {
                return Ok(Some((path.clone(), self.text.clone())));
            }

            let url = self.url_of(path)?;

            match self.downloader.get(&url, MAX_SOURCE_BYTES).await {
                Ok(answer) => return Ok(Some((path.clone(), source_text(path, &answer.bytes)?))),
                Err(PackageError::Status { status, .. }) if status == StatusCode::NOT_FOUND => {}
                Err(error) => return Err(error),
            }
        }

        Ok(None)
    }

    fn url_of(&self, path: &str) -> Result<Url, PackageError> {
        let mut url = self.index_url.clone();
        url.set_query(None);
        url.set_fragment(None);
        url.path_segments_mut().map_err(|()| PackageError::NotAPlugin)?.pop().extend(path.split('/'));

        Ok(url)
    }
}

fn redirect_target(url: &Url, response: &Response) -> Option<Url> {
    if !response.status().is_redirection() {
        return None;
    }

    // An address nobody can read leads nowhere, and the caller reports the status itself.
    let location = response.headers().get(LOCATION)?.to_str().ok()?;

    url.join(location).ok()
}

async fn read_body(response: Response, max_bytes: usize) -> Result<Vec<u8>, PackageError> {
    let mut body = Vec::new();
    let mut chunks = response.bytes_stream();

    while let Some(received) = chunks.next().await {
        let chunk = received.map_err(|error| PackageError::Download(GuardedError::Request(error.without_url())))?;

        if body.len() + chunk.len() > max_bytes {
            return Err(PackageError::TooBig);
        }

        body.extend_from_slice(&chunk);
    }

    Ok(body)
}

/// The last part of the path, the only one that may be shown: the rest of a url may hold a token.
pub(super) fn file_name(url: &Url) -> &str {
    let name = url.path_segments().and_then(|mut parts| parts.next_back());

    name.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use httpmock::MockServer;

    use super::*;
    use crate::bundle::{BuildError, Bundle, Import};
    use crate::package::Package;

    const INDEX: &str = "import { a } from './lib/a';\ndefinePlugin({ id: 'com.example.tv', api: 1, a });";

    async fn serve(files: &[(&'static str, &'static str)]) -> MockServer {
        let server = MockServer::start_async().await;

        for &(path, body) in files {
            let mock = server.mock_async(|when, then| {
                when.path(path);
                then.status(200).body(body);
            });

            mock.await;
        }

        server
    }

    async fn redirect(server: &MockServer, path: &'static str, target: &str) {
        let mock = server.mock_async(|when, then| {
            when.path(path);
            then.status(302).header("location", server.url(target));
        });

        mock.await;
    }

    async fn install(server: &MockServer, path: &str) -> Result<Bundle, BuildError> {
        let url = Url::parse(&server.url(path)).unwrap();
        let package = Package::from_link(&Downloader::local(), &url).await?;
        let (bundle, _) = Bundle::build(package.entry, &package.files).await?;

        Ok(bundle)
    }

    #[tokio::test]
    async fn imports_are_downloaded_from_where_the_redirect_led() {
        let server = serve(&[("/v2/index.ts", INDEX), ("/v2/lib/a.js", "export const a = 1;")]).await;
        redirect(&server, "/latest", "/v2/index.ts?token=1").await;

        let bundle = install(&server, "/latest").await.unwrap();
        let import = Import { from: "index.ts", specifier: "./lib/a" };

        assert_eq!(bundle.entry(), "index.ts");
        assert_eq!(bundle.resolve(import).as_deref(), Some("lib/a.js"));
    }

    #[tokio::test]
    async fn a_page_or_a_missing_file_is_not_a_plugin() {
        let server = serve(&[("/page", "<html>"), ("/index.ts", INDEX)]).await;

        let page = install(&server, "/page").await.unwrap_err();
        let missing = install(&server, "/index.ts").await.unwrap_err();
        let nothing = install(&server, "/nothing.ts").await.unwrap_err();

        assert!(matches!(page, BuildError::Package(PackageError::NotAPlugin)));
        assert!(matches!(missing, BuildError::NotFound { .. }));
        assert_eq!(nothing.to_string(), "the server answered 404 for nothing.ts");
    }

    #[tokio::test]
    async fn redirects_end() {
        let server = serve(&[]).await;
        redirect(&server, "/index.ts", "/index.ts").await;

        let error = install(&server, "/index.ts").await.unwrap_err();

        assert!(matches!(error, BuildError::Package(PackageError::TooManyRedirects)));
    }

    #[tokio::test]
    async fn only_https_and_only_the_internet() {
        let downloader = Downloader::new(NetConfig::direct());
        let get = async |url: &str| downloader.get(&Url::parse(url).unwrap(), 1).await.err();

        assert!(matches!(get("http://example.com/index.ts").await, Some(PackageError::NotHttps)));
        assert!(matches!(get("https://127.0.0.1/index.ts").await, Some(PackageError::Download(_))));
    }
}
