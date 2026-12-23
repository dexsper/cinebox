//! Subtitles in files of their own, which mpv takes only once the video itself is loaded.

use std::sync::{Arc, Weak};
use std::thread::{self, JoinHandle};

use libmpv2::Mpv;
use tracing::warn;

use super::read_tracks;
use crate::player::{SubtitleFile, TrackKind};

/// Stands for a missing title: mpv would show the end of the url, a token in it too.
pub(super) const UNTITLED: &str = "cinebox-untitled";

/// The subtitle files of the last load.
#[derive(Default)]
pub(super) struct SubtitleFiles {
    // The thread gives up once the list is replaced.
    files: Arc<[SubtitleFile]>,

    adding: Option<JoinHandle<()>>,

    // Threads of earlier loads that may still be giving up.
    stopping: Vec<JoinHandle<()>>,

    // mpv forgets a track picked before it is there.
    awaited: Option<i64>,
}

impl SubtitleFiles {
    /// Call it before the load: a pick made after it belongs to `files`.
    pub(super) fn replace(&mut self, files: &[SubtitleFile]) {
        self.files = files.into();
        self.awaited = None;

        self.stopping.retain(|thread| !thread.is_finished());
        self.stopping.extend(self.adding.take());
    }

    /// The viewer's last pick, `None` for no subtitles.
    pub(super) fn pick(&mut self, id: Option<i64>) {
        self.awaited = id.filter(|_| !self.files.is_empty());
    }

    /// Call it once the video is loaded. Does not wait for the files.
    pub(super) fn add_to(&mut self, mpv: &Mpv) {
        if self.files.is_empty() {
            return;
        }

        let client = match mpv.create_client(None) {
            Ok(client) => client,
            Err(error) => {
                warn!(%error, "mpv gave no client for the subtitles");
                return;
            }
        };

        let waiting = Arc::downgrade(&self.files);

        // `sub-add` returns only once the file is read, which would freeze the UI.
        let builder = thread::Builder::new().name(String::from("subtitles"));
        match builder.spawn(move || add_in_order(&client, &waiting)) {
            Ok(thread) => self.adding = Some(thread),
            Err(error) => warn!(%error, "cannot start the subtitle thread"),
        }
    }

    /// Repeats the pick as soon as its track is there.
    pub(super) fn select_awaited(&mut self, mpv: &Mpv) {
        let Some(id) = self.awaited else { return };

        // Until then the tracks are those of the previous video.
        let Some(adding) = &self.adding else { return };

        // Asked before the tracks are read, or the last file could be missed.
        let is_done = adding.is_finished();
        let tracks = read_tracks(mpv);
        let is_there = tracks.iter().any(|track| track.kind == TrackKind::Subtitle && track.id == id);
        if is_there || is_done {
            self.awaited = None;
        }

        if is_there && let Err(error) = mpv.set_property("sid", id) {
            warn!(%error, "mpv could not select a subtitle file");
        }
    }

    /// Ends the threads. Stops playback when there are any, which breaks off their downloads.
    pub(super) fn finish(&mut self, mpv: &Mpv) {
        self.replace(&[]);

        if self.stopping.is_empty() {
            return;
        }

        if let Err(error) = mpv.command("stop", &[]) {
            warn!(%error, "mpv stop failed");
            return;
        }

        for thread in self.stopping.drain(..) {
            if thread.join().is_err() {
                warn!("a subtitle thread panicked");
            }
        }
    }
}

// One after another, so that the tracks keep the order of the list.
fn add_in_order(client: &Mpv, waiting: &Weak<[SubtitleFile]>) {
    for index in 0.. {
        let Some(files) = waiting.upgrade() else { return };

        let Some(file) = files.get(index) else { return };

        let lang = file.lang.as_deref().unwrap_or_default();
        let title = file.title.as_deref().filter(|title| !title.is_empty()).unwrap_or(UNTITLED);
        if let Err(error) = client.command("sub-add", &[&file.url, "auto", title, lang]) {
            warn!(%error, index, "mpv could not load a subtitle");
        }
    }
}
