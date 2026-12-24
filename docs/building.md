**English** | [Русский](building.ru.md)

# Build from source

## 1. Toolchain

[Rust](https://rustup.rs/) **1.95+**, plus for your platform:

**Windows 10/11 x64:** MSVC C++ Build Tools, with `lib.exe` on `PATH`.\
The first build downloads libmpv (about 30 MB) into `crates/internal/cinebox-player/mpv-src/`.

**Linux:** a C compiler, `pkg-config`, and the system libmpv 0.35+ with headers.

```bash
# Debian / Ubuntu
sudo apt install build-essential pkg-config libmpv-dev

# Arch
sudo pacman -S --needed base-devel mpv
```

## 2. Build and run

```bash
git clone https://github.com/dexsper/cinebox.git
cd cinebox
cargo run -p cinebox --release
```

Tests:

```bash
cargo test --workspace
```

## Linux packages

**.deb:**

```bash
cargo install cargo-deb
cargo deb -p cinebox
```

**Flatpak** builds offline from `packaging/flatpak/` and needs [`org.flatpak.Builder`](https://flathub.org/apps/org.flatpak.Builder):

```bash
flatpak run org.flatpak.Builder --user --install --install-deps-from=flathub --force-clean \
  .flatpak-builder/build-dir packaging/flatpak/io.github.dexsper.cinebox.yml
```

> [!NOTE]
> After changing `Cargo.lock`, run `./scripts/flatpak-cargo-sources.sh` and commit the refreshed `cargo-sources.json`.

## Android APK

You need JDK 17+ and the Android SDK with NDK r28 (`ANDROID_HOME` set). Then add the Rust targets and cargo-ndk:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi
cargo install cargo-ndk --locked
```

Debug build:

```bash
./scripts/android-build.sh debug
```

Without `debug` it builds the release APK. It is signed when all four variables are set:

| Variable | What |
| --- | --- |
| `ANDROID_KEYSTORE_PATH` | Path to the keystore |
| `ANDROID_KEYSTORE_PASSWORD` | Keystore password |
| `ANDROID_KEY_ALIAS` | Key alias |
| `ANDROID_KEY_PASSWORD` | Key password |
