//! YouTube InnerTube media URLs for libmpv.

#![forbid(unsafe_code)]

mod challenge;
mod error;
mod formats;
mod http;
mod id;
mod jsc;
mod player;
mod resolve;

pub use error::Error;
pub use id::VideoId;
pub use jsc::{CachedPlayer, JsError, PlayerCache};
pub use resolve::{Playback, Resolver};
