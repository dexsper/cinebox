[English](README.md) | **Русский**

[Что и зачем](#что-это-и-зачем) | [Возможности](#возможности) | [Как это работает](#как-это-работает) | [Установка](#установка) | [Архитектура](#архитектура) | [Планы](#планы) | [Как помочь](#как-помочь) | [Отказ от ответственности](#отказ-от-ответственности)

![GitHub release](https://img.shields.io/github/v/release/dexsper/cinebox?style=flat-square) ![Windows x64](https://img.shields.io/badge/Windows-x64-0078d4?style=flat-square&logo=windows&logoColor=white) ![Linux x86_64](https://img.shields.io/badge/Linux-x86__64-fcc624?style=flat-square&logo=linux&logoColor=black) ![Android TV & phones 8.0+](https://img.shields.io/badge/Android_TV_%26_phones-8.0+-3ddc84?style=flat-square&logo=android&logoColor=white) ![Rust 1.95+](https://img.shields.io/badge/Rust-1.95+-dea584?style=flat-square&logo=rust) ![GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue?style=flat-square)

<p align="center">
  <img src="docs/screen-ru.png" alt="Cinebox на компьютере" width="78%">
  <img src="docs/phone-ru.png" alt="Cinebox на телефоне" width="20%">
</p>

## Что это и зачем

Cinebox - нативное приложение для Windows, Linux, Android TV и телефонов. Каталог фильмов и сериалов, поиск раздач и просмотр в одном окне, без браузера и без отдельного плеера.

По стеку это то же самое, к чему все привыкли в **LAMPA MX**: TMDB, Jackett или Prowlarr, TorrServer. Но LAMPA - сайт. Она открывается в браузере или в WebView, встроенный плеер мало какие кодеки умеет и часто тормозит, поэтому почти всегда поток уходит в VLC или MPC-HC. Плюс сам браузер отдельно ест память.

С TMDB отдельная история. В регионах, где `api.themoviedb.org` режут по DNS (в том числе в РФ), LAMPA ходит через чужой TMDB-прокси. Cinebox ходит на TMDB сам. Если обычный DNS хост не резолвит, срабатывает встроенный DNS-over-HTTPS: можно указать свой сервер, иначе Quad9 / DNS.SB / AliDNS. Отдельный плагин и чужой прокси не нужны.

Если TMDB режут ещё и по IP, Cinebox может ходить через кэширующий прокси: свой или публичный из мастера первого запуска. Это одно поле: «Настройки > TMDB > Адрес прокси». Сам прокси, [`cinebox-tmdb-proxy`](packaging/tmdb-proxy/README.md), лежит в каждом релизе, как его поднять, написано в его README. Если у прокси свой ключ TMDB, пользователям ключ не нужен.

## Возможности

**Каталог**

- Разделы: Фильмы, Мультфильмы, Сериалы, Аниме, в каждом свои подборки
- Подбор по жанрам, десятилетию, рейтингу и сортировке
- Списки: Смотрю, Запланировано, Просмотрено, Брошено и Нравится
- Главная: недавно просмотренные, ваши списки, тренды, популярное, лучшее
- Поиск фильмов, сериалов и людей с историей запросов
- Карточка тайтла: актеры, коллекция, рекомендации, похожее
- Страницы актеров и режиссеров
- Продолжение с места остановки для фильма или серии
- Продолжение на другом устройстве через свой TorrServer, в том числе из LAMPA

**Просмотр**

- Встроенный libmpv: MKV, HEVC и HDR без внешнего плеера
- Аппаратное декодирование видео на видеокарте
- На Android - ExoPlayer: 4K, HDR10 и Dolby Vision на аппаратном декодере
- Поиск раздач в Jackett или Prowlarr с фильтрами по качеству, HDR, озвучке и языку
- Стрим через TorrServer с прелоадом и автопереходом к следующему файлу
- Дорожки и субтитры, задержка субтитров, скорость, масштаб, нормализация звука
- Выбор дорожек, скорости и масштаба запоминается для раздачи
- Полный экран, автоскрытие панели и курсора, перемотка на 10 секунд
- Трейлеры с YouTube в том же плеере
- Пропуск интро, "ранее", титров и превью по TheIntroDB или главам файла, с автопропуском

**Приложение**

- Интерфейс на русском, английском и украинском, TMDB на том же языке
- Системный прокси для TMDB и парсера, TorrServer всегда напрямую
- Встроенный DNS-over-HTTPS для обхода DNS-блокировок
- Проверка подключения к TMDB, парсеру и TorrServer, спидтест

**Android TV**

- Управление с пульта: крестовина, медиакнопки и "Назад", как принято на Android TV
- Голосовой поиск и ввод текста с пульта в телефоне
- Отступ от краёв для телевизоров, которые обрезают картинку, настраивается в мастере первого запуска

**Телефоны на Android**

- Своя раскладка: разделы в нижней панели, поиск в заголовке, страницы в одну колонку
- Портретная и альбомная ориентация, при просмотре экран поворачивается горизонтально
- Плеер под пальцы: тап показывает панель, двойной тап сбоку перематывает

## Как это работает

```mermaid
flowchart LR
  UI[Cinebox] --> TMDB[TMDB]
  UI --> Parser[Jackett / Prowlarr]
  Parser --> TS[TorrServer]
  TS --> Player[libmpv / ExoPlayer]
  UI --> YT[Трейлеры YouTube]
  YT --> Player
  TMDB -.-> DoH[DoH если DNS не пускает]
  Parser -.-> DoH
```



1. **Каталог.** Cinebox ходит в TMDB по вашему ключу: главная, разделы, подбор, поиск, карточки, сезоны, картинки. Ответы и постеры складываются в SQLite, чтобы при плохой сети не грузить все заново.
2. **Раздачи.** По кнопке "Смотреть" название уходит в Jackett или Prowlarr. Из имен релизов вытаскиваются качество, HDR, озвучка, серии, и уже по этому фильтруется список. Обновить список можно кнопкой рядом с "Фильтрами", через 15 минут он обновится сам.
3. **Стрим.** Magnet отдается в TorrServer. Можно подождать прелоад, потом поток открывается в плеере. Браузер в этой схеме не участвует.
4. **История.** Позиция пишется в локальный SQLite по фильму или серии, не по торренту. С включенным "Запоминать позицию на сервере" то же время уходит в TorrServer, а при открытии важнее локальная позиция. С включенным "Продолжать на других устройствах" раздачи с сервера попадают в "Недавно просмотренные" (тайтл берется из карточки в раздаче или ищется в TMDB по названию), а позиция, сдвинутая на другом устройстве, важнее локальной. Карточки пишутся в формате LAMPA, так что приложения видят раздачи друг друга.
5. **Настройки плеера.** Откроете ту же раздачу снова - вернутся выбранные звуковая дорожка, субтитры, скорость и масштаб картинки. Размер и сдвиг субтитров действуют только в текущем просмотре. Громкость общая для приложения.
6. **Трейлеры.** С TMDB приходит ключ ролика, Cinebox достает подписанные ссылки YouTube и открывает их в том же плеере.
7. **Сеть.** TMDB и парсер могут идти через системный прокси. Если этот путь не проходит и включен обход DNS, хост резолвится по DoH и запрос уходит напрямую. TorrServer без прокси.



## Установка

Сборки лежат в **[GitHub Releases](https://github.com/dexsper/cinebox/releases)**:

- **Windows x64:** распакуйте zip и запустите `cinebox.exe`. Настройки и база хранятся в той же папке.
- **Linux x86_64**, на выбор:
  - **Flatpak** (любой дистрибутив): `flatpak install --user cinebox-*.flatpak`. Появится в меню приложений и в GNOME Software или Discover; рантайм и кодеки приходят с Flathub. Для обновления поставьте новый файл поверх. Настройки и база лежат в `~/.var/app/io.github.dexsper.cinebox/`.
  - **.deb** (Debian 12+, Ubuntu 24.04+, Mint 22+): `sudo apt install ./cinebox_*.deb`. Использует системную libmpv.
  - **AppImage** (Debian 12, Ubuntu 24.04, Fedora 37 или новее): `chmod +x` и запустить. libmpv внутри. Ярлык в меню и обновления дают [Gear Lever](https://flathub.org/apps/it.mijorus.gearlever) или AppImageLauncher, как для любого AppImage.

  Вне Flatpak настройки в `~/.config/cinebox`, база в `~/.local/share/cinebox`.
- **Android TV и телефоны** (Android 8.0+, ARM): поставьте `cinebox-*-android.apk`. APK один на оба, раскладка подстраивается под устройство.

Сам Cinebox не ставит TMDB, парсер и TorrServer, их нужно поднять отдельно:


| Что                                                                                                | Куда в настройках | Типичный адрес          |
| -------------------------------------------------------------------------------------------------- | ----------------- | ----------------------- |
| Ключ [TMDB](https://www.themoviedb.org/settings/api)                                               | TMDB              | -                       |
| [Jackett](https://github.com/Jackett/Jackett) или [Prowlarr](https://github.com/Prowlarr/Prowlarr) | Парсер            | `http://127.0.0.1:9117` |
| [TorrServer](https://github.com/YouROK/TorrServer)                                                 | TorrServer        | `http://127.0.0.1:8090` |

На Android `127.0.0.1` подходит только для того, что запущено на самом телевизоре или телефоне. Для сервера на другом компьютере укажите его адрес в локальной сети.

> [!IMPORTANT]
> В TMDB нужен короткий API-ключ (32 шестнадцатеричных символа). JWT-токен сюда не подходит.

При первом запуске откройте настройки (шестеренка) и пропишите ключ и адреса. Там же можно проверить ключ TMDB, парсер и пингануть TorrServer. Если каталог пустой из-за блокировки TMDB, не выключайте обход DNS - по умолчанию он включен.

### Сборка из исходников

Нужно, если собираетесь править код или релиза еще нет.

1. [Rust](https://rustup.rs/) **1.95+** и инструменты платформы:
   - Windows 10/11 x64: MSVC C++ Build Tools (`lib.exe` должен быть в `PATH`). Первая сборка скачает libmpv (около 30 МБ) в `crates/cinebox-player/mpv-src/`.
   - Linux: компилятор C, `pkg-config` и системная libmpv 0.35+ с заголовками.
     - Debian/Ubuntu: `sudo apt install build-essential pkg-config libmpv-dev`
     - Arch: `sudo pacman -S --needed base-devel mpv`
2. Клонировать и запустить:

```bash
git clone https://github.com/dexsper/cinebox.git
cd cinebox
cargo run -p cinebox --release
```

3. Тесты: `cargo test --workspace`.

Пакеты для Linux: .deb собирается через `cargo install cargo-deb && cargo deb -p cinebox`. Flatpak собирается офлайн из `packaging/flatpak/` (нужен [`org.flatpak.Builder`](https://flathub.org/apps/org.flatpak.Builder)); после изменения `Cargo.lock` запустите `./scripts/flatpak-cargo-sources.sh` и закоммитьте обновленный `cargo-sources.json`.

```bash
flatpak run org.flatpak.Builder --user --install --install-deps-from=flathub --force-clean \
  .flatpak-builder/build-dir packaging/flatpak/io.github.dexsper.cinebox.yml
```

APK для Android: JDK 17+, Android SDK с NDK r28 (`ANDROID_HOME`), Rust-таргеты `aarch64-linux-android` и `armv7-linux-androideabi` и `cargo install cargo-ndk --locked`.

```bash
./scripts/android-build.sh debug
```

Без `debug` собирается релизный APK. Он подписывается, если заданы `ANDROID_KEYSTORE_PATH`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` и `ANDROID_KEY_PASSWORD`.



## Архитектура

Репозиторий разбит на несколько крейтов. Окно и экраны живут в `cinebox`, остальное - библиотеки.


| Крейт                | Что делает                                      |
| -------------------- | ----------------------------------------------- |
| `cinebox`            | Окно (egui/eframe), экраны, переводы            |
| `cinebox-core`       | Модели, `settings.json`, SQLite (кэш, история, списки) |
| `cinebox-tmdb`       | Запросы к TMDB, подборки разделов, подбор       |
| `cinebox-net`        | HTTP: прокси, DoH, повторы                      |
| `cinebox-indexer`    | Jackett и Prowlarr, разбор названий раздач, озвучки, фильтры |
| `cinebox-torrserver` | Клиент TorrServer, разбор файлов/серий          |
| `cinebox-player`     | libmpv через OpenGL; ExoPlayer на Android       |
| `cinebox-youtube`    | YouTube InnerTube и расшифровка подписи для плеера |
| `cinebox-skip`       | Данные о сегментах для пропуска (TheIntroDB; расширяемо) |
| `cinebox-typograf`   | Типографика заголовков (ru / en-US)             |
| `cinebox-android`    | Точка входа Android; Java-часть (ExoPlayer, MediaSession, голосовой ввод, клавиатура) лежит в `android/` |
| `cinebox-tmdb-proxy` | Кэширующий прокси TMDB для своего сервера, отдельный бинарь ([установка](packaging/tmdb-proxy/README.md)) |

## Планы

- [ ] Пропуск заставки и титров
  - [x] Сторонний API (TheIntroDB)
  - [ ] Свой анализатор на Chromaprint
- [x] Категории на главной и свои списки (Избранное, Просмотрено)
- [x] Мастер первого запуска
- [x] Сборка под Linux
- [x] Приложение для Android TV
- [x] Раскладка для телефонов на Android
- [ ] Синхронизация воспроизведения между клиентами



## Как помочь

Баги и идеи - в Issues. Правки кода - через pull request.

1. Форк, ветка от `master`.
2. Перед пушем прогоните `cargo test --workspace`.
3. Лучше один PR на одну тему. Если правка большая, сначала issue.
4. Ключи, `settings.json` и sqlite в коммит не кладите.

Если трогали SQLx `query!` или миграции, обновите офлайн-данные скриптом `scripts/sqlx-prepare`

## Отказ от ответственности

Cinebox - медиаплеер и каталог. Он не размещает, не загружает и не распространяет защищенный авторским правом контент.
Пользователи сами отвечают за то, что открывают, и за соблюдение законов.
Продукт использует TMDB API, но не одобрен и не сертифицирован TMDB.