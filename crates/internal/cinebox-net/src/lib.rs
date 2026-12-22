//! Unified outgoing-HTTP layer for every cinebox crate.
//!
//! One place decides how a request leaves the machine: through the system
//! proxy, directly, or — when the primary path fails and the DNS bypass is
//! enabled — directly with hostnames resolved over DoH (Quad9 / DNS.SB /
//! AliDNS), sidestepping ISP-level DNS blocking of TMDB.

#![forbid(unsafe_code)]

mod address;
mod client;
mod doh;
mod guarded;
mod proxy;

pub use address::is_internet_host;
pub use client::{plain_client, send_resilient};
pub use guarded::{GuardedError, Reach, send_guarded};
pub use proxy::http_proxy_url;

/// Default `User-Agent` for every outgoing request; a caller may override it.
pub const USER_AGENT: &str = concat!("cinebox/", env!("CARGO_PKG_VERSION"));

/// Snapshot of the network settings shared by every outgoing HTTP client.
///
/// Doubles as the cache key for the long-lived `reqwest` clients.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct NetConfig {
    /// System proxy for the primary connection path.
    pub use_system_proxy: bool,
    /// Resolve hosts over DoH when the primary path cannot reach the server.
    pub dns_bypass: bool,
    /// Optional user DoH endpoint, tried before the built-in providers.
    pub custom_doh_url: String,
}

impl NetConfig {
    /// Direct connection: no proxy, no DoH (the TorrServer policy).
    #[must_use]
    pub fn direct() -> Self {
        Self::default()
    }
}
