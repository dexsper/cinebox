//! The app's one YouTube resolver, and the file that keeps its preprocessed TV player across runs.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cinebox_core::AppDirs;
use cinebox_youtube::{CachedPlayer, PlayerCache, Resolver};
use tracing::{debug, warn};

const YOUTUBE_ORIGIN: &str = "https://www.youtube.com";
const PLAYER_FILE: &str = "youtube-player.js";

/// A resolver that keeps its player in the data directory, or in memory only when there is none.
pub(crate) fn resolver() -> Arc<Resolver> {
    let cache = match AppDirs::system() {
        Ok(dirs) => Some(Arc::new(PlayerFile { path: dirs.data.join(PLAYER_FILE) }) as Arc<dyn PlayerCache>),
        Err(error) => {
            warn!(%error, "no data directory, the youtube player is downloaded on every run");
            None
        }
    };

    Arc::new(Resolver::new(YOUTUBE_ORIGIN, cache))
}

/// One player in one file: a `<key> <signature timestamp>` line, then the code. Saving another key replaces it.
#[derive(Debug)]
struct PlayerFile {
    path: PathBuf,
}

impl PlayerCache for PlayerFile {
    fn load(&self, key: &str) -> Option<CachedPlayer> {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                warn!(%error, path = %self.path.display(), "cannot read the cached youtube player");
                return None;
            }
        };
        let player = parse(&text, key);

        if player.is_none() {
            debug!(key, "the cached youtube player is for another build");
        }

        player
    }

    fn save(&self, key: &str, player: &CachedPlayer) {
        if let Err(error) = write(&self.path, key, player) {
            warn!(%error, path = %self.path.display(), "cannot cache the youtube player");
        }
    }
}

fn parse(text: &str, key: &str) -> Option<CachedPlayer> {
    let (header, code) = text.split_once('\n')?;
    let (stored_key, signature_timestamp) = header.split_once(' ')?;

    if stored_key != key {
        return None;
    }

    let signature_timestamp = signature_timestamp.parse().ok()?;

    Some(CachedPlayer { signature_timestamp, code: code.to_owned() })
}

/// Through a temporary file and a rename, so that a crash mid-write leaves the old player or none, never half.
fn write(path: &Path, key: &str, player: &CachedPlayer) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    let header = format!("{key} {}\n", player.signature_timestamp);

    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }

    fs::write(&temporary, [header.as_bytes(), player.code.as_bytes()].concat())?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player() -> CachedPlayer {
        CachedPlayer { signature_timestamp: 20_802, code: "var a = 1;\nvar b = 2;".to_owned() }
    }

    #[test]
    fn a_saved_player_loads_under_its_key() {
        let dir = std::env::temp_dir().join(format!("cinebox-youtube-cache-{}", std::process::id()));
        let file = PlayerFile { path: dir.join(PLAYER_FILE) };

        file.save("abcd1234-tv-v1", &player());

        assert_eq!(file.load("abcd1234-tv-v1"), Some(player()));
        assert_eq!(file.load("ffff0000-tv-v1"), None);

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_header_is_a_miss() {
        assert_eq!(parse("abcd1234-tv-v1\ncode", "abcd1234-tv-v1"), None);
        assert_eq!(parse("abcd1234-tv-v1 sts\ncode", "abcd1234-tv-v1"), None);
    }
}
