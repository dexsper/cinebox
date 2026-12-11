**English** | [Русский](README.ru.md)

[What and why](#what-and-why) | [Features](#features) | [How it works](#how-it-works) | [Install](#install) | [Architecture](#architecture) | [Roadmap](#roadmap) | [Contributing](#contributing) | [Disclaimer](#disclaimer)

![GitHub release](https://img.shields.io/github/v/release/dexsper/cinebox?style=flat-square) ![Windows x64](https://img.shields.io/badge/Windows-x64-0078d4?style=flat-square&logo=windows&logoColor=white) ![Linux x86_64](https://img.shields.io/badge/Linux-x86__64-fcc624?style=flat-square&logo=linux&logoColor=black) ![Android TV & phones 8.0+](https://img.shields.io/badge/Android_TV_%26_phones-8.0+-3ddc84?style=flat-square&logo=android&logoColor=white) ![Rust 1.95+](https://img.shields.io/badge/Rust-1.95+-dea584?style=flat-square&logo=rust) ![GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue?style=flat-square)

<p align="center">
  <img src="docs/screen-en.png" alt="Cinebox on the desktop" width="78%">
  <img src="docs/phone-en.png" alt="Cinebox on a phone" width="20%">
</p>

## What and why

Cinebox is a native app for Windows, Linux, Android TV & phones. Movie and series catalog, torrent search, and playback in one window: no browser, no extra player.

The stack is the same one people already use in **LAMPA MX**: TMDB, Jackett or Prowlarr, TorrServer. LAMPA is a website. It runs in a browser or a WebView, the built-in player handles few codecs and often stutters, so the stream almost always ends up in VLC or MPC-HC. The browser also eats RAM on its own.

TMDB is a separate story. In regions where `api.themoviedb.org` is DNS-blocked (including Russia), LAMPA goes through someone else's TMDB proxy. Cinebox talks to TMDB itself. If regular DNS cannot resolve the host, built-in DNS-over-HTTPS kicks in: you can set your own server, otherwise Quad9 / DNS.SB / AliDNS. No extra plugin and no third-party proxy.

If TMDB is blocked by IP too, Cinebox can go through a caching proxy: your own or a public one from the first-run wizard. It is one field, Settings > TMDB > Proxy address. The proxy, [`cinebox-tmdb-proxy`](packaging/tmdb-proxy/README.md), comes with every release, and its README says how to run it. If the proxy has its own TMDB key, users need none.

## Features

**Catalog**

- Sections: Movies, Cartoons, Series, Anime, each with its own themed shelves
- Discover: filter by genre, decade, rating, and sort order
- Lists: Watching, Plan to watch, Completed, Dropped, and Liked
- Home: recently watched, your lists, trending, popular, top rated
- Search for movies, series, and people with query history
- Title pages with cast, collections, recommendations, and similar titles
- Actor and director pages
- Resume from the last position per movie or episode
- Continue on another device through your TorrServer, LAMPA included

**Playback**

- Built-in libmpv: MKV, HEVC, and HDR play without an external player
- Hardware video decoding on the GPU
- On Android, ExoPlayer: 4K, HDR10, and Dolby Vision on the hardware decoder
- Torrent search via Jackett or Prowlarr with quality, HDR, voice, and language filters
- Streaming through TorrServer with preload and auto-play of the next file
- Audio and subtitle tracks, subtitle delay, speed, scale, loudness normalization
- Track, speed, and scale choices remembered per torrent
- Fullscreen with auto-hiding controls and cursor, 10-second seek
- YouTube trailers in the same player
- Skip intro, recap, credits, and preview from TheIntroDB or the file's chapters, with optional auto-skip

**App**

- English, Russian, and Ukrainian UI; TMDB content follows the UI language
- System proxy for TMDB and the parser; TorrServer always connects directly
- Built-in DNS-over-HTTPS to get around DNS blocks
- Connection checks for TMDB, the parser, and TorrServer, plus a speed test

**Android TV**

- Remote control: D-pad, media keys, and Back the way Android TV apps work
- Voice search and typing from the phone remote
- Edge margin for TVs that crop the picture, set in the first-run wizard

**Android phones**

- Phone layout: sections in a bottom bar, search in the title bar, pages in one column
- Portrait and landscape; playback turns to landscape
- Touch player: tap for the controls, double tap on a side to seek

## How it works

```mermaid
flowchart LR
  UI[Cinebox] --> TMDB[TMDB]
  UI --> Parser[Jackett / Prowlarr]
  Parser --> TS[TorrServer]
  TS --> Player[libmpv / ExoPlayer]
  UI --> YT[YouTube trailers]
  YT --> Player
  TMDB -.-> DoH[DoH if DNS is blocked]
  Parser -.-> DoH
```

1. **Catalog.** Cinebox calls TMDB with your key: home, sections, discover, search, title pages, seasons, images. Responses and posters go into SQLite so a bad network does not force a full reload.
2. **Releases.** The Watch button sends the title to Jackett or Prowlarr. Quality, HDR, voice, and episodes are parsed out of release names, then the list is filtered on that. The refresh button next to Filters reloads the list, and it reloads itself after 15 minutes.
3. **Stream.** The magnet goes to TorrServer. You can wait for preload, then the stream opens in the player. No browser in this path.
4. **Watch history.** Progress is written to local SQLite as you watch, keyed by title or episode, not by torrent. With "Remember position on the server" on, the same time goes to TorrServer, and on open the local position wins. With "Continue on other devices" on, torrents on the server join Recently watched, matched to TMDB by the card in the torrent or by name, and a position another device moved wins. Cards are written in the format LAMPA reads, so each app sees the other's torrents.
5. **Player settings.** Open the same torrent again and the last audio track, subtitles, speed, and video scale come back. Subtitle size and delay last for the current playback only. Volume is app-wide.
6. **Trailers.** TMDB gives a video id. Cinebox talks to YouTube InnerTube, deciphers the player JS signature, and feeds the media URLs into the same player.
7. **Network.** TMDB and the parser can use the system proxy. If that path fails and DNS bypass is on, the host is resolved over DoH and the request goes out direct. TorrServer is never proxied.

## Install

Get a build from **[GitHub Releases](https://github.com/dexsper/cinebox/releases)**:

- **Windows x64:** unpack the zip and run `cinebox.exe`. Settings and the database stay in that folder.
- **Linux x86_64**, pick one:
  - **Flatpak** (any distribution): `flatpak install --user cinebox-*.flatpak`. Shows up in the app menu and in GNOME Software or Discover; the runtime and codecs come from Flathub. To update, install the newer file over it. Settings and the database live in `~/.var/app/io.github.dexsper.cinebox/`.
  - **.deb** (Debian 12+, Ubuntu 24.04+, Mint 22+): `sudo apt install ./cinebox_*.deb`. Uses the system libmpv.
  - **AppImage** (Debian 12, Ubuntu 24.04, Fedora 37 or newer): `chmod +x` and run. libmpv is inside. For a menu entry and updates, open it with [Gear Lever](https://flathub.org/apps/it.mijorus.gearlever) or AppImageLauncher, like any other AppImage.

  Outside Flatpak, settings go to `~/.config/cinebox` and the database to `~/.local/share/cinebox`.
- **Android TV and phones** (Android 8.0+, ARM): install `cinebox-*-android.apk`. One APK for both; the layout follows the device.

Cinebox does not ship TMDB, a parser, or TorrServer. You run those yourself:

| What | Settings | Typical URL |
| --- | --- | --- |
| [TMDB](https://www.themoviedb.org/settings/api) API key | TMDB | - |
| [Jackett](https://github.com/Jackett/Jackett) or [Prowlarr](https://github.com/Prowlarr/Prowlarr) | Parser | `http://127.0.0.1:9117` |
| [TorrServer](https://github.com/YouROK/TorrServer) | TorrServer | `http://127.0.0.1:8090` |

On Android, `127.0.0.1` works only for what runs on the TV or phone itself; for a server on another machine, use its LAN address.

> [!IMPORTANT]
> TMDB wants the short API key (32 hex characters). A JWT access token will not work here.

On first launch, open Settings (gear) and fill in the key and URLs. Same screen can check the TMDB key, the parser, and ping TorrServer. If the catalog is empty because TMDB is blocked, leave DNS bypass on: it is on by default.

### Build from source

For hacking on the code, or if there is no release yet.

1. [Rust](https://rustup.rs/) **1.95+** and the platform toolchain:
   - Windows 10/11 x64: MSVC C++ Build Tools (`lib.exe` on `PATH`). The first build downloads libmpv (about 30 MB) into `crates/cinebox-player/mpv-src/`.
   - Linux: a C compiler, `pkg-config`, and the system libmpv 0.35+ with headers.
     - Debian/Ubuntu: `sudo apt install build-essential pkg-config libmpv-dev`
     - Arch: `sudo pacman -S --needed base-devel mpv`
2. Clone and run:

```bash
git clone https://github.com/dexsper/cinebox.git
cd cinebox
cargo run -p cinebox --release
```

3. Tests: `cargo test --workspace`.

Linux packages: `cargo install cargo-deb && cargo deb -p cinebox` builds the .deb. The Flatpak builds offline from `packaging/flatpak/` (needs [`org.flatpak.Builder`](https://flathub.org/apps/org.flatpak.Builder)); after changing `Cargo.lock`, run `./scripts/flatpak-cargo-sources.sh` and commit the refreshed `cargo-sources.json`.

```bash
flatpak run org.flatpak.Builder --user --install --install-deps-from=flathub --force-clean \
  .flatpak-builder/build-dir packaging/flatpak/io.github.dexsper.cinebox.yml
```

Android APK: JDK 17+, the Android SDK with NDK r28 (`ANDROID_HOME`), the Rust targets `aarch64-linux-android` and `armv7-linux-androideabi`, and `cargo install cargo-ndk --locked`.

```bash
./scripts/android-build.sh debug
```

Without `debug` it builds the release APK, signed when `ANDROID_KEYSTORE_PATH`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, and `ANDROID_KEY_PASSWORD` are set.

## Architecture

The repo is split into crates. The window and screens live in `cinebox`, the rest are libraries.

| Crate | What it does |
| --- | --- |
| `cinebox` | Window (egui/eframe), screens, translations |
| `cinebox-core` | Models, `settings.json`, SQLite (cache, history, lists) |
| `cinebox-tmdb` | TMDB requests, section shelves, discover queries |
| `cinebox-net` | HTTP: proxy, DoH, retries |
| `cinebox-indexer` | Jackett and Prowlarr, release-name parse, voices, filters |
| `cinebox-torrserver` | TorrServer client, file/episode parse |
| `cinebox-player` | libmpv over OpenGL; ExoPlayer on Android |
| `cinebox-youtube` | YouTube InnerTube and signature decipher for the player |
| `cinebox-skip` | Skip-segment data (TheIntroDB; extensible for other sources) |
| `cinebox-typograf` | Title typography (ru / en-US) |
| `cinebox-android` | Android entry point; the Java side (ExoPlayer, MediaSession, voice input, keyboard) is in `android/` |
| `cinebox-tmdb-proxy` | Self-hostable TMDB caching proxy, a separate binary ([setup](packaging/tmdb-proxy/README.md)) |

## Roadmap

- [ ] Skip intro and credits
  - [x] Third-party API (TheIntroDB)
  - [ ] Custom Chromaprint-based analyzer
- [x] Categories on the home screen, plus custom lists (Favorites, Watched)
- [x] First-run wizard
- [x] Linux build
- [x] Android TV app
- [x] Android phone layout
- [ ] Playback sync between clients

## Contributing

Bugs and ideas go in Issues. Code changes go through a pull request.

1. Fork, branch off `master`.
2. Run `cargo test --workspace` before you push.
3. One PR per topic is better. If the change is large, open an issue first.
4. Do not commit keys, `settings.json`, or sqlite files.

If you touched SQLx `query!` or migrations, refresh offline data with `scripts/sqlx-prepare`

## Disclaimer

Cinebox is a media player and a catalog. It does not host, upload, or distribute copyrighted content.
Users are responsible for what they open and for following the law.
This product uses the TMDB API but is not endorsed or certified by TMDB.
