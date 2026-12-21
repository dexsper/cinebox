//! Trailer streams from YouTube.

use std::sync::Arc;

use cinebox_net::NetConfig;
use cinebox_youtube::{Playback, Resolver, VideoId};
use tracing::warn;

use super::JobError;

pub(crate) async fn resolve_youtube(
    resolver: Arc<Resolver>,
    key: String,
    net: NetConfig,
) -> Result<Playback, JobError> {
    let id = VideoId::parse(&key)?;

    tracing::debug!(id = id.as_str(), proxy = net.use_system_proxy, dns_bypass = net.dns_bypass, "youtube resolve job");

    let play = match resolver.resolve(&id, &net).await {
        Ok(play) => play,
        Err(error) => {
            warn!(%error, id = id.as_str(), "youtube resolve failed");
            return Err(error.into());
        }
    };

    tracing::debug!(id = id.as_str(), has_audio = play.audio_url.is_some(), "youtube resolve ok");

    Ok(play)
}
