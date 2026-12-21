//! The thread that owns the `QuickJS` runtime: it keeps one player loaded until the player id changes.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;

use super::engine::{Challenge, Engine};
use super::preprocess::preprocess;
use super::{CachedPlayer, JsError, PlayerCache, PlayerId};

const MEBIBYTE: usize = 1_024 * 1_024;
/// oxc parses and `QuickJS` runs the player recursively; a 2 MiB thread overflows on the web player.
const STACK_BYTES: usize = 32 * MEBIBYTE;
/// Changes whenever `preprocess` changes its output, so that a cached player of an older build is not reused.
const PREPROCESS_VERSION: u32 = 1;

type Job = Box<dyn FnOnce(&mut Players) + Send>;

/// Handle to the JS thread. Dropping it lets the thread finish its job and joins it.
pub(crate) struct JsWorker {
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl JsWorker {
    /// Start the thread. When the OS refuses one, every job fails with `JsError::WorkerGone`.
    pub(crate) fn spawn(cache: Option<Arc<dyn PlayerCache>>) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let builder = std::thread::Builder::new().name("youtube-js".to_owned()).stack_size(STACK_BYTES);
        let spawned = builder.spawn(move || {
            let mut players = Players { cache, loaded: None };

            for job in inbox {
                job(&mut players);
            }
        });

        match spawned {
            Ok(thread) => Self { jobs: Some(jobs), thread: Some(thread) },
            Err(error) => {
                tracing::warn!(%error, "cannot start the youtube js thread");
                Self { jobs: None, thread: None }
            }
        }
    }

    /// Run `job` on the JS thread and wait for its result without blocking the async runtime.
    pub(crate) async fn run<T, F>(&self, job: F) -> Result<T, JsError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Players) -> Result<T, JsError> + Send + 'static,
    {
        let Some(jobs) = &self.jobs else { return Err(JsError::WorkerGone) };
        let (reply, answer) = tokio::sync::oneshot::channel();
        let boxed: Job = Box::new(move |players| {
            // The caller may have been cancelled meanwhile; then nobody wants the answer.
            if reply.send(job(players)).is_err() {
                tracing::debug!("youtube js answer dropped, the caller went away");
            }
        });

        jobs.send(boxed).map_err(|_| JsError::WorkerGone)?;

        answer.await.map_err(|_| JsError::WorkerGone)?
    }
}

impl std::fmt::Debug for JsWorker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("JsWorker").field("is_running", &self.jobs.is_some()).finish_non_exhaustive()
    }
}

impl Drop for JsWorker {
    fn drop(&mut self) {
        drop(self.jobs.take());

        let Some(thread) = self.thread.take() else { return };

        // A job runs under the engine's time budget, so the join is bounded.
        if thread.join().is_err() {
            tracing::warn!("youtube js thread panicked");
        }
    }
}

/// What the JS thread holds between jobs.
pub(crate) struct Players {
    cache: Option<Arc<dyn PlayerCache>>,
    loaded: Option<LoadedPlayer>,
}

struct LoadedPlayer {
    id: PlayerId,
    signature_timestamp: u32,
    engine: Engine,
}

impl Players {
    /// The signature timestamp of `id` when its solvers are in memory or in the disk cache, `None` when the player
    /// must be downloaded and passed to [`Players::load`].
    pub(crate) fn prepare(&mut self, id: &PlayerId) -> Option<u32> {
        if let Some(loaded) = self.loaded.as_ref().filter(|loaded| loaded.id == *id) {
            return Some(loaded.signature_timestamp);
        }

        let cache = self.cache.as_ref()?;
        let cached = cache.load(&cache_key(id))?;
        let engine = match Engine::load(&cached.code) {
            Ok(engine) => engine,
            Err(error) => {
                tracing::warn!(%error, player = id.as_str(), "cached youtube player does not run");
                return None;
            }
        };

        tracing::debug!(player = id.as_str(), "youtube player from the disk cache");

        let signature_timestamp = cached.signature_timestamp;
        self.loaded = Some(LoadedPlayer { id: id.clone(), signature_timestamp, engine });

        Some(signature_timestamp)
    }

    /// Preprocess and run a downloaded player, store it in the disk cache, and return its signature timestamp.
    pub(crate) fn load(&mut self, id: &PlayerId, player: &str) -> Result<u32, JsError> {
        let signature_timestamp = signature_timestamp(player).ok_or(JsError::NoTimestamp)?;
        let code = preprocess(player)?;
        let engine = Engine::load(&code)?;

        self.loaded = Some(LoadedPlayer { id: id.clone(), signature_timestamp, engine });

        if let Some(cache) = &self.cache {
            cache.save(&cache_key(id), &CachedPlayer { signature_timestamp, code });
        }

        Ok(signature_timestamp)
    }

    /// Answers in the order of `challenges`.
    pub(crate) fn solve(&self, id: &PlayerId, challenges: &[(Challenge, String)]) -> Result<Vec<String>, JsError> {
        let Some(loaded) = self.loaded.as_ref().filter(|loaded| loaded.id == *id) else {
            return Err(JsError::NotLoaded);
        };

        challenges.iter().map(|(challenge, input)| loaded.engine.solve(*challenge, input)).collect()
    }
}

fn cache_key(id: &PlayerId) -> String {
    format!("{}-tv-v{PREPROCESS_VERSION}", id.as_str())
}

/// yt-dlp `_extract_signature_timestamp`: `signatureTimestamp:20802` (or `sts:`) in the player.
fn signature_timestamp(player: &str) -> Option<u32> {
    ["signatureTimestamp", "sts"].iter().find_map(|key| timestamp_after(player, key))
}

fn timestamp_after(player: &str, key: &str) -> Option<u32> {
    const MIN_DIGITS: usize = 5;
    const MAX_DIGITS: usize = 8;

    for (start, _) in player.match_indices(key) {
        let rest = player.get(start + key.len()..)?.trim_start();
        let Some(rest) = rest.strip_prefix(':') else { continue };
        let rest = rest.trim_start();
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();

        if !(MIN_DIGITS..=MAX_DIGITS).contains(&digits) {
            continue;
        }

        let Some(value) = rest.get(..digits).and_then(|digits| digits.parse().ok()) else { continue };

        return Some(value);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_signature_timestamp() {
        let player = "var a={sts:12};b={signatureTimestamp:20802,c:1}";

        assert_eq!(signature_timestamp(player), Some(20_802));
    }

    #[test]
    fn accepts_the_eight_digit_form() {
        assert_eq!(signature_timestamp("x={sts : 20790001}"), Some(20_790_001));
    }

    #[test]
    fn misses_a_player_without_one() {
        assert_eq!(signature_timestamp("var a=1"), None);
    }
}
