//! How the desktop player (libmpv) shows a file's end to the app, which reads
//! [`Player::snapshot`] once a frame: auto-next, the end of the sleep timer
//! and the watched mark all wait for `eof`.

#![cfg(not(target_os = "android"))]

use std::thread;
use std::time::{Duration, Instant};

use cinebox_player::{Decoding, Error, Media, MpvPlayer, Player, Snapshot, StreamKind};

/// A generated clip, so the tests need no media file.
const CLIP: &str = "av://lavfi:testsrc=duration=1:size=64x48:rate=25";
/// The app polls once a frame.
const FRAME: Duration = Duration::from_millis(16);
/// Longer than the clip plays, with room for a slow start.
const CLIP_LIMIT: Duration = Duration::from_secs(5);
/// How long the end is watched once reached.
const HOLD: Duration = Duration::from_secs(1);
/// Past any end: a skip of the credits seeks to the end of the file.
const PAST_THE_END_SECS: f64 = 3_600.0;

/// Loads the clip and waits until it plays.
fn load(player: &MpvPlayer) -> Result<(), Error> {
    let media = Media {
        url: CLIP,
        headers: &[],
        audio_url: None,
        http_proxy: None,
        start_seconds: 0.0,
        loudnorm: false,
        decoding: Decoding::Software,
        kind: StreamKind::Unknown,
        subtitles: &[],
    };
    player.load(&media)?;

    let is_playing = wait_for(player, |snapshot| snapshot.duration > 0.0 && !snapshot.eof);
    assert!(is_playing, "the clip never started: {:?}", player.snapshot());

    Ok(())
}

/// Polls once a frame until `is_reached` or [`CLIP_LIMIT`]; `true` when reached.
fn wait_for(player: &MpvPlayer, is_reached: impl Fn(&Snapshot) -> bool) -> bool {
    let started = Instant::now();

    while started.elapsed() < CLIP_LIMIT {
        if is_reached(&player.snapshot()) {
            return true;
        }

        thread::sleep(FRAME);
    }

    false
}

/// Every poll over [`HOLD`].
fn watch(player: &MpvPlayer) -> Vec<Snapshot> {
    let started = Instant::now();
    let mut snapshots = Vec::new();

    while started.elapsed() < HOLD {
        snapshots.push(player.snapshot());
        thread::sleep(FRAME);
    }

    snapshots
}

fn wait_for_end(player: &MpvPlayer) {
    let is_ended = wait_for(player, |snapshot| snapshot.eof);
    assert!(is_ended, "no poll saw the end: {:?}", player.snapshot());
}

/// The end reached and held: the last frame, with the file loaded.
fn assert_end_held(player: &MpvPlayer) {
    wait_for_end(player);

    for snapshot in watch(player) {
        assert!(snapshot.eof, "the end was not held: {snapshot:?}");
        assert!(snapshot.duration > 0.0 && snapshot.time > 0.0, "the file was unloaded: {snapshot:?}");
    }
}

#[test]
fn natural_end_stays_visible() -> Result<(), Error> {
    let player = MpvPlayer::headless()?;

    load(&player)?;
    assert_end_held(&player);

    Ok(())
}

#[test]
fn seek_to_the_end_stays_visible() -> Result<(), Error> {
    let player = MpvPlayer::headless()?;
    load(&player)?;

    player.seek_to(PAST_THE_END_SECS)?;
    assert_end_held(&player);

    Ok(())
}

#[test]
fn load_after_the_end_plays() -> Result<(), Error> {
    let player = MpvPlayer::headless()?;

    load(&player)?;
    wait_for_end(&player);
    load(&player)?;

    let snapshots = watch(&player);
    let playing = snapshots.iter().filter(|snapshot| !snapshot.paused && snapshot.time > 0.0).count();

    assert!(playing > 0, "the next file stayed paused: {:?}", snapshots.last());
    Ok(())
}

/// Play pressed on the last frame after the sleep timer's pause, by the
/// media keys too: every poll sees it, so the timer can wake the screen.
#[test]
fn play_at_the_end_stays_unpaused() -> Result<(), Error> {
    let player = MpvPlayer::headless()?;
    load(&player)?;
    wait_for_end(&player);

    player.set_paused(true)?;
    player.set_paused(false)?;

    for snapshot in watch(&player) {
        assert!(snapshot.eof && !snapshot.paused, "play was undone: {snapshot:?}");
    }

    Ok(())
}
