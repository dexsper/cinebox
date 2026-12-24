**English** | [Русский](README.ru.md)

[What and why](#what-and-why) | [Features](#features) | [How it works](#how-it-works) | [Install](#install) | [Architecture](#architecture) | [Contributing](#contributing) | [Disclaimer](#disclaimer)

![GitHub release](https://img.shields.io/github/v/release/dexsper/cinebox?style=flat-square) ![Windows x64](https://img.shields.io/badge/Windows-x64-0078d4?style=flat-square&logo=windows&logoColor=white) ![Linux x86_64](https://img.shields.io/badge/Linux-x86__64-fcc624?style=flat-square&logo=linux&logoColor=black) ![Android TV & phones 8.0+](https://img.shields.io/badge/Android_TV_%26_phones-8.0+-3ddc84?style=flat-square&logo=android&logoColor=white) ![Rust 1.95+](https://img.shields.io/badge/Rust-1.95+-dea584?style=flat-square&logo=rust) ![GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue?style=flat-square)

<p align="center">
  <img src="docs/screen-en.png" alt="Cinebox on the desktop" width="78%">
  <img src="docs/phone-en.png" alt="Cinebox on a phone" width="20%">
</p>

## What and why

Cinebox is a native app for Windows, Linux, Android TV & phones.\
Movie and series catalog, torrent search, and playback in one window.

People often open a website in a browser for this, and the browser alone eats RAM.\
The player there does not open every video and often stutters,\
so the movie ends up in VLC or MPC-HC anyway.

Cinebox is made so that one program is enough: no browser, no extra player.

<details>
<summary><b>How it compares to other apps</b></summary>

| | No browser inside on a PC | Watch right away, no downloading first | No other player needed | Platforms |
| --- | :-: | :-: | :-: | --- |
| **Cinebox** | ✅ | ✅ | ✅ | Windows, Linux, Android, Android TV |
| **Stremio** | ❌ | ✅ | ✅ | Windows, Linux, macOS, Android, iOS, Android TV, Samsung TV, LG TV |
| **Jellyfin** | ❌ | ❌ | ✅ | Windows, Linux, macOS, Android, iOS, Android TV, Samsung TV, LG TV |
| **LAMPA** | ❌ | ✅ | ❌ | Any browser, Android, Android TV, Samsung TV, LG TV |

</details>

## Features

It is the same program on a computer, a TV, and a phone;\
the layout, the controls, and the player adapt to the device.

<details>
<summary><b>Catalog</b></summary>

- Sections: Movies, Cartoons, Series, Anime, each with its own themed shelves
- Discover: filter by genre, decade, rating, and sort order
- Lists: Watching, Plan to watch, Completed, Dropped, and Liked
- Home: recently watched, your lists, trending, popular, top rated
- Search for movies, series, and people with query history
- Title pages with cast, collections, recommendations, and similar titles
- Actor and director pages
- Resume from the last position per movie or episode
- Continue on another device through your TorrServer, LAMPA included

</details>

<details>
<summary><b>Playback</b></summary>

- Built-in libmpv: MKV, HEVC, and HDR play without an external player
- Hardware video decoding on the GPU; the decoder can be set by hand
- On Android, ExoPlayer: 4K, HDR10, and Dolby Vision on the hardware decoder
- Torrent search via Jackett or Prowlarr with quality, HDR, voice, and language filters
- Streaming through TorrServer with preload and auto-play of the next file
- Audio and subtitle tracks, subtitle delay, speed, scale, loudness normalization
- Track, speed, and scale choices remembered per torrent
- Picture in picture on computers and phones
- Sleep timer: pause after a set time or at the end of the video
- YouTube trailers in the same player
- Skip intro, recap, credits, and preview from TheIntroDB or the file's chapters, with optional auto-skip

</details>

<details>
<summary><b>App</b></summary>

- English, Russian, and Ukrainian UI; TMDB content follows the UI language
- System proxy for TMDB and the parser; TorrServer always connects directly
- Built-in DNS-over-HTTPS to get around DNS blocks
- Connection checks for TMDB, the parser, and TorrServer, plus a speed test
- On Android TV: voice search and typing from the phone remote
- On Android TV: edge margin for TVs that crop the picture, set in the first-run wizard

</details>

## How it works

You pick a movie, Cinebox finds a torrent, TorrServer downloads it, and the video goes straight to the player.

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

<details>
<summary><b>Step by step</b></summary>

1. **Catalog.** Cinebox calls TMDB with your key: home, sections, discover, search, title pages, seasons, images. Responses and posters go into SQLite so a bad network does not force a full reload.
2. **Releases.** The Watch button sends the title to Jackett or Prowlarr. Quality, HDR, voice, and episodes are parsed out of release names, then the list is filtered on that. The refresh button next to Filters reloads the list, and it reloads itself after 15 minutes.
3. **Stream.** The magnet goes to TorrServer. You can wait for preload, then the stream opens in the player. No browser in this path.
4. **Watch history.** Progress is written to local SQLite as you watch, keyed by title or episode, not by torrent. With "Remember position on the server" on, the same time goes to TorrServer, and on open the local position wins. With "Continue on other devices" on, torrents on the server join Recently watched, matched to TMDB by the card in the torrent or by name, and a position another device moved wins. Cards are written in the format LAMPA reads, so each app sees the other's torrents.
5. **Player settings.** Open the same torrent again and the last audio track, subtitles, speed, and video scale come back. Subtitle size and delay last for the current playback only. Volume is app-wide.
6. **Trailers.** TMDB gives a video id. Cinebox asks YouTube InnerTube for the media URLs and feeds them into the same player.
7. **Network.** TMDB and the parser can use the system proxy. If that path fails and DNS bypass is on, the host is resolved over DoH and the request goes out direct. TorrServer is never proxied.

</details>

## Install

Get a build from **[GitHub Releases](https://github.com/dexsper/cinebox/releases)**:

- **Windows x64:** unpack the zip and run `cinebox.exe`. Settings and the database stay in that folder.
- **Android TV and phones** (Android 8.0+, ARM): install `cinebox-*-android.apk`. One APK for both.

<details>
<summary><b>Linux x86_64</b></summary>

Pick one:

- **Flatpak** (any distribution): `flatpak install --user cinebox-*.flatpak`. Shows up in the app menu and in GNOME Software or Discover; the runtime and codecs come from Flathub. To update, install the newer file over it. Settings and the database live in `~/.var/app/io.github.dexsper.cinebox/`.
- **.deb** (Debian 12+, Ubuntu 24.04+, Mint 22+): `sudo apt install ./cinebox_*.deb`. Uses the system libmpv.
- **AppImage** (Debian 12, Ubuntu 24.04, Fedora 37 or newer): `chmod +x` and run. libmpv is inside. For a menu entry and updates, open it with [Gear Lever](https://flathub.org/apps/it.mijorus.gearlever) or AppImageLauncher, like any other AppImage.

Outside Flatpak, settings go to `~/.config/cinebox` and the database to `~/.local/share/cinebox`.

</details>

Cinebox does not ship TMDB, a parser, or TorrServer. You run those yourself:

| What | Settings | Typical URL |
| --- | --- | --- |
| [TMDB](https://www.themoviedb.org/settings/api) API key | TMDB | - |
| [Jackett](https://github.com/Jackett/Jackett) or [Prowlarr](https://github.com/Prowlarr/Prowlarr) | Parser | `http://127.0.0.1:9117` |
| [TorrServer](https://github.com/YouROK/TorrServer) | TorrServer | `http://127.0.0.1:8090` |

> [!IMPORTANT]
> TMDB wants the short API key (32 hex characters). A JWT access token will not work here.

<details>
<summary><b>First launch</b></summary>

On first launch, open Settings (gear) and fill in the key and URLs. Same screen can check the TMDB key, the parser, and ping TorrServer.

On Android, `127.0.0.1` works only for what runs on the TV or phone itself; for a server on another machine, use its LAN address.

</details>

### If TMDB is blocked

In Russia and a few other countries `api.themoviedb.org` is blocked by DNS.\
Cinebox gets around it on its own with DNS-over-HTTPS, which is on by default.\
You can set your own server; otherwise it uses Quad9, DNS.SB, and AliDNS.

If TMDB is blocked by IP too, you need a proxy:\
a public one from the first-run wizard or your own.\
Enter its address in Settings > TMDB > Proxy address.\
If the proxy has its own TMDB key, users need none.

The proxy, `cinebox-tmdb-proxy`, comes with every release. **[How to run your own](packaging/tmdb-proxy/README.md)**

### Build from source

For hacking on the code, or if there is no release yet. **[How to build for Windows, Linux, and Android](docs/building.md)**

## Architecture

The repo is split into crates. The window and screens live in `cinebox`, the rest are libraries.

<details>
<summary><b>All crates</b></summary>

| Crate | What it does |
| --- | --- |
| `cinebox` | Window (egui/eframe), screens, translations |
| `cinebox-core` | Models, `settings.json`, SQLite (cache, history, lists) |
| `cinebox-tmdb` | TMDB requests, section shelves, discover queries |
| `cinebox-net` | HTTP: proxy, DoH, retries |
| `cinebox-indexer` | Jackett and Prowlarr, release-name parse, voices, filters |
| `cinebox-torrserver` | TorrServer client, file/episode parse |
| `cinebox-player` | libmpv over OpenGL; ExoPlayer on Android |
| `cinebox-youtube` | YouTube InnerTube media URLs for the player |
| `cinebox-skip` | Skip-segment data (TheIntroDB; extensible for other sources) |
| `cinebox-plugins` | JavaScript plugins: install, run, update |
| `cinebox-typograf` | Title typography (ru / en-US) |
| `cinebox-android` | Android entry point; the Java side is in `android/` |
| `cinebox-tmdb-proxy` | Self-hostable TMDB caching proxy, a separate binary ([setup](packaging/tmdb-proxy/README.md)) |

</details>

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
