use std::error::Error;
use std::iter;

use cinebox_net::GuardedError;

use crate::MEBIBYTE;

/// Why a request made for a plugin got no answer. Texts are shown to the author of the plugin. None holds a url, which
/// may carry a token.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FetchError {
    #[error("{0} is not in the plugin's `hosts`")]
    NotAllowed(String),

    #[error("only http and https urls can be fetched, not {0}")]
    Scheme(String),

    #[error("{0:?} is not a url, method or header that can be sent")]
    Malformed(String),

    #[error("the header {0:?} is set by the app")]
    ForbiddenHeader(String),

    #[error("the server redirects, and the request does not allow it")]
    Redirected,

    #[error("the server redirects too many times")]
    TooManyRedirects,

    #[error("the server is too slow")]
    TimedOut,

    #[error("the response is larger than {} MB", .0 / MEBIBYTE)]
    TooBig(usize),

    /// Shown with its causes: `the request failed` alone does not help the author.
    #[error("{}", with_causes(.0))]
    Network(#[source] GuardedError),
}

fn with_causes(error: &GuardedError) -> String {
    let causes = iter::successors(error.source(), |cause| (*cause).source());
    causes.fold(error.to_string(), |text, cause| format!("{text}: {cause}"))
}
