//! What the desktop player (libmpv) sends for a stream, and how it reports one it cannot play.

#![cfg(not(target_os = "android"))]

use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use cinebox_player::{Decoding, Failure, Media, MpvPlayer, Player, Snapshot};

const CLIP: &str = "av://lavfi:testsrc=duration=1:size=64x48:rate=25";
/// The app polls once a frame.
const FRAME: Duration = Duration::from_millis(16);
const LIMIT: Duration = Duration::from_secs(10);

fn media(url: &str) -> Media<'_> {
    Media {
        url,
        headers: &[],
        audio_url: None,
        http_proxy: None,
        start_seconds: 0.0,
        loudnorm: false,
        decoding: Decoding::Software,
    }
}

/// Polls once a frame until `is_reached` or [`LIMIT`]; `true` when reached.
fn wait_for(player: &MpvPlayer, is_reached: impl Fn(&Snapshot) -> bool) -> bool {
    let started = Instant::now();

    while started.elapsed() < LIMIT {
        if is_reached(&player.snapshot()) {
            return true;
        }

        thread::sleep(FRAME);
    }

    false
}

/// Answers every request with 404 and hands over its lines.
fn refusing_server() -> io::Result<(String, mpsc::Receiver<Vec<String>>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://{}", listener.local_addr()?);
    let (sender, requests) = mpsc::channel();

    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };

            let lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<String> = lines.take_while(|line| !line.is_empty()).collect();
            let answer = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            if stream.write_all(answer).is_err() || sender.send(request).is_err() {
                return;
            }
        }
    });

    Ok((base, requests))
}

#[test]
fn an_unreadable_stream_is_a_failure_until_the_next_load() -> Result<(), Box<dyn std::error::Error>> {
    let (base, _requests) = refusing_server()?;
    let player = MpvPlayer::headless()?;

    player.load(&media(&format!("{base}/gone.mp4")))?;
    let has_failed = wait_for(&player, |snapshot| snapshot.failure == Some(Failure::Network));
    assert!(has_failed, "the failure was not reported: {:?}", player.snapshot());

    player.load(&media(CLIP))?;
    assert_eq!(player.snapshot().failure, None);
    let is_playing = wait_for(&player, |snapshot| snapshot.time > 0.0);
    assert!(is_playing, "the next file never started: {:?}", player.snapshot());
    assert_eq!(player.snapshot().failure, None);

    Ok(())
}

#[test]
fn a_header_with_a_comma_arrives_whole() -> Result<(), Box<dyn std::error::Error>> {
    let (base, requests) = refusing_server()?;
    let player = MpvPlayer::headless()?;
    let headers = [String::from("X-First: KHTML, like Gecko"), String::from("X-Second: b")];

    let url = format!("{base}/video.mp4");
    player.load(&Media { headers: &headers, ..media(&url) })?;

    let request = requests.recv_timeout(LIMIT)?;
    assert!(headers.iter().all(|header| request.contains(header)), "{request:?}");

    Ok(())
}

#[test]
fn a_separate_audio_url_is_requested_whole() -> Result<(), Box<dyn std::error::Error>> {
    let (base, requests) = refusing_server()?;
    let player = MpvPlayer::headless()?;

    let audio_url = format!("{base}/audio;itag=251:x,y");
    player.load(&Media { audio_url: Some(&audio_url), ..media(CLIP) })?;

    let request = requests.recv_timeout(LIMIT)?;
    assert!(request[0].starts_with("GET /audio;itag=251:x,y "), "{request:?}");

    Ok(())
}
