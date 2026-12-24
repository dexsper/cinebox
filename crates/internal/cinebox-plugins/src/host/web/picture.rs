//! Pictures the app itself loads for a plugin. They come from where the plugin may go, but without its cookies and
//! headers, and the plugin need not run.

use reqwest::Response;
use url::Url;

use super::hop::Hop;
use super::{Access, FetchAnswer, FetchError, Route, SharedNet, answer, send};
use crate::MEBIBYTE;

const MAX_PICTURE_BYTES: usize = 8 * MEBIBYTE;

struct PictureRoute<'registry> {
    net: &'registry SharedNet,
    access: &'registry Access,
}

impl Route for PictureRoute<'_> {
    async fn send(&self, hop: &Hop) -> Result<Response, FetchError> {
        let reach = self.access.reach_picture(&hop.url)?;

        send(self.net, hop.request(), reach).await
    }
}

/// How many pictures are loaded at once is up to the caller.
///
/// # Errors
///
/// Everything but an answer: a status like 404 is an answer.
pub(crate) async fn fetch_picture(net: &SharedNet, access: &Access, url: Url) -> Result<FetchAnswer, FetchError> {
    answer(&PictureRoute { net, access }, Hop::for_picture(url), MAX_PICTURE_BYTES).await
}

#[cfg(test)]
mod tests {
    use httpmock::MockServer;

    use super::*;

    /// Loads the picture at `path` of `server`, the only address a plugin has in its settings.
    async fn fetch(server: &MockServer, path: &str) -> Result<FetchAnswer, FetchError> {
        let access = Access { hosts: Vec::new(), own_servers: vec![(server.host(), server.port())] };

        fetch_picture(&SharedNet::default(), &access, Url::parse(&server.url(path)).unwrap()).await
    }

    async fn serve_big(server: &MockServer, size_bytes: usize) {
        let mock = server.mock_async(|when, then| {
            when.path("/big.jpg");
            then.status(200).body(vec![b' '; size_bytes]);
        });

        mock.await;
    }

    async fn redirect(server: &MockServer, target: String) {
        let mock = server.mock_async(|when, then| {
            when.path("/away.jpg");
            then.status(302).header("location", target).header("set-cookie", "a=1; Path=/");
        });

        mock.await;
    }

    #[tokio::test]
    async fn the_biggest_picture_allowed_is_loaded() {
        let server = MockServer::start_async().await;
        serve_big(&server, MAX_PICTURE_BYTES).await;

        let answer = fetch(&server, "/big.jpg").await.unwrap();

        assert_eq!(answer.body.len(), MAX_PICTURE_BYTES);
    }

    #[tokio::test]
    async fn a_bigger_picture_is_refused() {
        let server = MockServer::start_async().await;
        serve_big(&server, MAX_PICTURE_BYTES + 1).await;

        let error = fetch(&server, "/big.jpg").await.unwrap_err();

        assert_eq!(error.to_string(), "the response is larger than 8 MB");
    }

    #[tokio::test]
    async fn a_redirect_is_followed_without_cookies() {
        let server = MockServer::start_async().await;
        redirect(&server, server.url("/1.jpg")).await;
        let picture = server.mock_async(|when, then| {
            when.path("/1.jpg").header_missing("cookie");
            then.status(200).body("picture");
        });
        picture.await;

        let answer = fetch(&server, "/away.jpg").await.unwrap();

        assert_eq!(answer.body, b"picture");
    }

    #[tokio::test]
    async fn a_redirect_to_an_address_out_of_reach_is_refused() {
        let (server, neighbour) = (MockServer::start_async().await, MockServer::start_async().await);
        redirect(&server, neighbour.url("/1.jpg")).await;
        let picture = neighbour.mock_async(|when, then| {
            when.path("/1.jpg");
            then.status(200).body("picture");
        });
        let picture = picture.await;

        let error = fetch(&server, "/away.jpg").await.unwrap_err();

        assert!(matches!(error, FetchError::NotAllowed(_)), "{error}");
        assert_eq!(picture.calls_async().await, 0);
    }

    #[tokio::test]
    async fn a_redirect_to_a_file_is_refused() {
        let server = MockServer::start_async().await;
        redirect(&server, "file:///etc/passwd".to_owned()).await;

        let error = fetch(&server, "/away.jpg").await.unwrap_err();

        assert!(matches!(error, FetchError::Scheme(_)), "{error}");
    }

    #[tokio::test]
    async fn redirects_end() {
        let server = MockServer::start_async().await;
        redirect(&server, server.url("/away.jpg")).await;

        let error = fetch(&server, "/away.jpg").await.unwrap_err();

        assert!(matches!(error, FetchError::TooManyRedirects), "{error}");
    }
}
