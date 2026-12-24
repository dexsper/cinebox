[English](building.md) | **Русский**

# Сборка из исходников

## 1. Инструменты

[Rust](https://rustup.rs/) **1.95+** и инструменты для вашей платформы:

**Windows 10/11 x64:** MSVC C++ Build Tools, `lib.exe` должен быть в `PATH`.\
Первая сборка скачает libmpv (около 30 МБ) в `crates/internal/cinebox-player/mpv-src/`.

**Linux:** компилятор C, `pkg-config` и системная libmpv 0.35+ с заголовками.

```bash
# Debian / Ubuntu
sudo apt install build-essential pkg-config libmpv-dev

# Arch
sudo pacman -S --needed base-devel mpv
```

## 2. Сборка и запуск

```bash
git clone https://github.com/dexsper/cinebox.git
cd cinebox
cargo run -p cinebox --release
```

Тесты:

```bash
cargo test --workspace
```

## Пакеты для Linux

**.deb:**

```bash
cargo install cargo-deb
cargo deb -p cinebox
```

**Flatpak** собирается офлайн из `packaging/flatpak/`, нужен [`org.flatpak.Builder`](https://flathub.org/apps/org.flatpak.Builder):

```bash
flatpak run org.flatpak.Builder --user --install --install-deps-from=flathub --force-clean \
  .flatpak-builder/build-dir packaging/flatpak/io.github.dexsper.cinebox.yml
```

> [!NOTE]
> После изменения `Cargo.lock` запустите `./scripts/flatpak-cargo-sources.sh` и закоммитьте обновленный `cargo-sources.json`.

## APK для Android

Нужны JDK 17+ и Android SDK с NDK r28 (задан `ANDROID_HOME`). Затем добавьте Rust-таргеты и cargo-ndk:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi
cargo install cargo-ndk --locked
```

Отладочная сборка:

```bash
./scripts/android-build.sh debug
```

Без `debug` собирается релизный APK. Он подписывается, если заданы все четыре переменные:

| Переменная | Что это |
| --- | --- |
| `ANDROID_KEYSTORE_PATH` | Путь к keystore |
| `ANDROID_KEYSTORE_PASSWORD` | Пароль keystore |
| `ANDROID_KEY_ALIAS` | Алиас ключа |
| `ANDROID_KEY_PASSWORD` | Пароль ключа |
