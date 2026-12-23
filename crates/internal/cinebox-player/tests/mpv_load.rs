//! What the desktop player (libmpv) sends for a stream, and how it reports one it cannot play.

#![cfg(not(target_os = "android"))]

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use cinebox_player::{
    Decoding, Failure, Media, MpvPlayer, Player, Snapshot, StreamKind, SubtitleFile, Track, TrackKind,
};

const CLIP: &str = "av://lavfi:testsrc=duration=1:size=64x48:rate=25";
const SUBTITLES: &str = "1\n00:00:00,000 --> 00:00:01,000\nHello\n";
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
        kind: StreamKind::Unknown,
        subtitles: &[],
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

/// Answers every request with [`SUBTITLES`].
fn subtitle_server() -> io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://{}", listener.local_addr()?);

    let length = SUBTITLES.len();
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
    let answer = format!("{head}{SUBTITLES}");

    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };

            let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let is_whole = lines.any(|line| line.is_empty());
            if !is_whole {
                return;
            }

            if stream.write_all(answer.as_bytes()).is_err() {
                return;
            }
        }
    });

    Ok(base)
}

/// Never answers. Hands over its connections.
fn silent_server() -> io::Result<(String, mpsc::Receiver<TcpStream>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let base = format!("http://{}", listener.local_addr()?);
    let (sender, connections) = mpsc::channel();

    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };

            if sender.send(stream).is_err() {
                return;
            }
        }
    });

    Ok((base, connections))
}

fn english_subtitles(base: &str) -> SubtitleFile {
    let url = format!("{base}/full.srt");
    let lang = Some(String::from("en"));
    let title = Some(String::from("Full"));

    SubtitleFile { url, lang, title, format: None }
}

/// The track that [`english_subtitles`] become.
fn english_track() -> Track {
    let lang = Some(String::from("en"));
    let title = Some(String::from("Full"));

    Track { id: 1, kind: TrackKind::Subtitle, lang, title, selected: false }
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

#[test]
fn a_subtitle_file_becomes_a_track_with_its_title_and_language() -> Result<(), Box<dyn std::error::Error>> {
    let base = subtitle_server()?;
    let player = MpvPlayer::headless()?;
    let subtitles = [english_subtitles(&base)];

    player.load(&Media { subtitles: &subtitles, ..media(CLIP) })?;

    let expected = english_track();
    let is_added = wait_for(&player, |_| player.tracks().contains(&expected));
    assert!(is_added, "the subtitle never became a track: {:?}", player.tracks());

    Ok(())
}

#[test]
fn a_subtitle_file_without_a_title_does_not_show_its_url() -> Result<(), Box<dyn std::error::Error>> {
    let base = subtitle_server()?;
    let player = MpvPlayer::headless()?;
    let subtitles = [SubtitleFile { title: None, ..english_subtitles(&base) }];

    player.load(&Media { subtitles: &subtitles, ..media(CLIP) })?;

    let expected = Track { title: None, ..english_track() };
    let is_added = wait_for(&player, |_| player.tracks().contains(&expected));
    assert!(is_added, "the track has a title: {:?}", player.tracks());

    Ok(())
}

#[test]
fn a_subtitle_file_picked_right_after_the_load_is_on() -> Result<(), Box<dyn std::error::Error>> {
    let base = subtitle_server()?;
    let player = MpvPlayer::headless()?;
    let subtitles = [english_subtitles(&base)];

    player.load(&Media { subtitles: &subtitles, ..media(CLIP) })?;
    player.select_subtitle(Some(1))?;

    let expected = Track { selected: true, ..english_track() };
    let is_on = wait_for(&player, |_| player.tracks().contains(&expected));
    assert!(is_on, "the subtitle is not selected: {:?}", player.tracks());

    Ok(())
}

#[test]
fn dropping_the_player_breaks_off_a_subtitle_download() -> Result<(), Box<dyn std::error::Error>> {
    let (base, connections) = silent_server()?;
    let player = MpvPlayer::headless()?;
    let subtitles = [english_subtitles(&base)];
    player.load(&Media { subtitles: &subtitles, ..media(CLIP) })?;
    // The download starts with the picture, while the player is polled.
    wait_for(&player, |snapshot| snapshot.time > 0.0);
    let mut download = connections.recv_timeout(LIMIT)?;
    download.set_read_timeout(Some(LIMIT))?;

    drop(player);

    let mut request = Vec::new();
    let is_closed = download.read_to_end(&mut request).is_ok();
    assert!(is_closed, "the download went on without the player");

    Ok(())
}
