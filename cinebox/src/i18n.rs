//! UI copy via rust-i18n. Active locale is [`apply`].

pub(crate) mod errors;

use std::borrow::Cow;

use cinebox_core::{HomeRowId, LibraryList, ListStatus, MediaDetails, MediaKind, Section, UiLanguage};
use cinebox_tmdb::{DiscoverSort, SectionRow, ShelfId, company, genre, keyword};
use rust_i18n::t;

/// Sync rust-i18n with the settings language.
pub(crate) fn apply(lang: UiLanguage) {
    rust_i18n::set_locale(locale_code(lang));
}

fn locale_code(lang: UiLanguage) -> &'static str {
    match lang {
        UiLanguage::English => "en",
        UiLanguage::Russian => "ru",
        UiLanguage::Ukrainian => "uk",
    }
}

/// The OS language, when Cinebox has a translation for it.
#[must_use]
pub(crate) fn system_language() -> Option<UiLanguage> {
    let locale = sys_locale::get_locale()?;
    language_for_locale(&locale)
}

/// `ru-RU`, `uk_UA.UTF-8`, `en` → the matching UI language.
fn language_for_locale(locale: &str) -> Option<UiLanguage> {
    let code = locale.split(['-', '_', '.']).next()?;
    match code.to_ascii_lowercase().as_str() {
        "en" => Some(UiLanguage::English),
        "ru" => Some(UiLanguage::Russian),
        "uk" => Some(UiLanguage::Ukrainian),
        _ => None,
    }
}

/// Look up a key stored as data (settings catalog, etc.).
#[must_use]
pub(crate) fn tr(key: &str) -> Cow<'_, str> {
    t!(key)
}

#[must_use]
pub(crate) fn home_row_title(id: HomeRowId) -> Cow<'static, str> {
    match id {
        HomeRowId::RecentlyWatched => t!("home.recently_watched"),
        HomeRowId::Watching => t!("home.watching"),
        HomeRowId::Planned => t!("home.planned"),
        HomeRowId::NowPlaying => t!("home.now_playing"),
        HomeRowId::TrendingDay => t!("home.trending_day"),
        HomeRowId::TrendingWeek => t!("home.trending_week"),
        HomeRowId::PopularMovies => t!("home.popular_movies"),
        HomeRowId::PopularTv => t!("home.popular_tv"),
        HomeRowId::TopRatedMovies => t!("home.top_rated_movies"),
        HomeRowId::TopRatedTv => t!("home.top_rated_tv"),
    }
}

#[must_use]
pub(crate) fn shelf_title(id: ShelfId) -> Cow<'static, str> {
    let row = match id {
        ShelfId::Home(id) => return home_row_title(id),
        ShelfId::Section(_, row) => row,
    };

    match row {
        SectionRow::RecentlyWatched => t!("shelf.recently_watched"),
        SectionRow::NowPlaying => t!("shelf.now_playing"),
        SectionRow::Popular => t!("shelf.popular"),
        SectionRow::Upcoming => t!("shelf.upcoming"),
        SectionRow::Recommended => t!("shelf.recommended"),
        SectionRow::ThisWeek => t!("shelf.this_week"),
        SectionRow::Airing => t!("shelf.airing"),
        SectionRow::Series => t!("shelf.series"),
        SectionRow::Films => t!("shelf.films"),
        SectionRow::New => t!("shelf.new"),
        SectionRow::LastYear => t!("shelf.last_year"),
        SectionRow::WorthRewatch => t!("shelf.worth_rewatch"),
        SectionRow::HighRated => t!("shelf.high_rated"),
        SectionRow::Family => t!("shelf.family"),
        SectionRow::Classics => t!("shelf.classics"),
        SectionRow::Golden2000s => t!("shelf.golden_2000s"),
        SectionRow::Comedy2000s => t!("shelf.comedy_2000s"),
        SectionRow::ModernComedy => t!("shelf.modern_comedy"),
        SectionRow::Genre(genre) => genre_name(genre),
        SectionRow::Keyword(keyword) => keyword_name(keyword),
        SectionRow::Studio(studio) => Cow::Borrowed(studio_name(studio)),
    }
}

#[must_use]
pub(crate) fn section_title(section: Section) -> Cow<'static, str> {
    match section {
        Section::Movies => t!("rail.movies"),
        Section::Cartoons => t!("rail.cartoons"),
        Section::Tv => t!("rail.tv"),
        Section::Anime => t!("rail.anime"),
    }
}

/// Localized TMDB genre name; empty for ids the app never offers.
#[must_use]
pub(crate) fn genre_name(id: u32) -> Cow<'static, str> {
    match id {
        genre::ACTION => t!("genre.action"),
        genre::ADVENTURE => t!("genre.adventure"),
        genre::ANIMATION => t!("genre.animation"),
        genre::COMEDY => t!("genre.comedy"),
        genre::CRIME => t!("genre.crime"),
        genre::DOCUMENTARY => t!("genre.documentary"),
        genre::DRAMA => t!("genre.drama"),
        genre::FAMILY => t!("genre.family"),
        genre::FANTASY => t!("genre.fantasy"),
        genre::HISTORY => t!("genre.history"),
        genre::HORROR => t!("genre.horror"),
        genre::MUSIC => t!("genre.music"),
        genre::MYSTERY => t!("genre.mystery"),
        genre::ROMANCE => t!("genre.romance"),
        genre::SCI_FI => t!("genre.sci_fi"),
        genre::THRILLER => t!("genre.thriller"),
        genre::WAR => t!("genre.war"),
        genre::WESTERN => t!("genre.western"),
        genre::ACTION_ADVENTURE => t!("genre.action_adventure"),
        genre::KIDS => t!("genre.kids"),
        genre::REALITY => t!("genre.reality"),
        genre::SCI_FI_FANTASY => t!("genre.sci_fi_fantasy"),
        genre::WAR_POLITICS => t!("genre.war_politics"),
        _ => Cow::Borrowed(""),
    }
}

fn keyword_name(id: u32) -> Cow<'static, str> {
    match id {
        keyword::VAMPIRE => t!("keyword.vampire"),
        keyword::ROBOT => t!("keyword.robot"),
        keyword::ISEKAI => t!("keyword.isekai"),
        keyword::ROMANCE => t!("keyword.romance"),
        keyword::TIME_TRAVEL => t!("keyword.time_travel"),
        keyword::SUPERHERO => t!("keyword.superhero"),
        _ => Cow::Borrowed(""),
    }
}

/// Studio brand names are not translated.
fn studio_name(id: u32) -> &'static str {
    match id {
        company::PIXAR => "Pixar",
        company::DREAMWORKS_ANIMATION => "DreamWorks Animation",
        company::DISNEY_ANIMATION => "Walt Disney Animation Studios",
        company::GHIBLI => "Studio Ghibli",
        _ => "",
    }
}

#[must_use]
pub(crate) fn list_status_label(status: ListStatus) -> Cow<'static, str> {
    match status {
        ListStatus::Watching => t!("library.watching"),
        ListStatus::Planned => t!("library.planned"),
        ListStatus::Completed => t!("library.completed"),
        ListStatus::Dropped => t!("library.dropped"),
    }
}

#[must_use]
pub(crate) fn library_list_label(list: LibraryList) -> Cow<'static, str> {
    match list {
        LibraryList::Status(status) => list_status_label(status),
        LibraryList::Liked => t!("library.liked"),
    }
}

#[must_use]
pub(crate) fn discover_sort_label(sort: DiscoverSort) -> Cow<'static, str> {
    match sort {
        DiscoverSort::Popular => t!("discover.sort_popular"),
        DiscoverSort::Rating => t!("discover.sort_rating"),
        DiscoverSort::Newest => t!("discover.sort_newest"),
        DiscoverSort::Revenue => t!("discover.sort_revenue"),
    }
}

#[must_use]
pub(crate) fn kind_label(kind: MediaKind) -> Cow<'static, str> {
    match kind {
        MediaKind::Tv => t!("discover.series"),
        MediaKind::Movie | MediaKind::Person => t!("discover.movies"),
    }
}

/// Format `125` → `2h 5m` / `2 ч 5 мин`.
#[must_use]
pub(crate) fn format_runtime(minutes: u32) -> String {
    let hours = minutes / 60;
    let mins = minutes % 60;

    if hours == 0 {
        return t!("media.runtime.m", mins = mins).into_owned();
    }

    if mins == 0 {
        return t!("media.runtime.h", hours = hours).into_owned();
    }

    t!("media.runtime.hm", hours = hours, mins = mins).into_owned()
}

fn format_seasons(count: u32) -> String {
    if uses_slavic_plural() {
        return match slavic_plural(count) {
            SlavicPlural::One => t!("media.seasons.one", count = count).into_owned(),
            SlavicPlural::Few => t!("media.seasons.few", count = count).into_owned(),
            SlavicPlural::Many => t!("media.seasons.many", count = count).into_owned(),
        };
    }

    if count == 1 {
        return t!("media.seasons.one", count = count).into_owned();
    }

    t!("media.seasons.other", count = count).into_owned()
}

fn format_episodes(count: u32) -> String {
    if uses_slavic_plural() {
        return match slavic_plural(count) {
            SlavicPlural::One => t!("media.episodes.one", count = count).into_owned(),
            SlavicPlural::Few => t!("media.episodes.few", count = count).into_owned(),
            SlavicPlural::Many => t!("media.episodes.many", count = count).into_owned(),
        };
    }

    if count == 1 {
        return t!("media.episodes.one", count = count).into_owned();
    }

    t!("media.episodes.other", count = count).into_owned()
}

/// "134 releases", with the plural form of the UI language.
#[must_use]
pub(crate) fn format_releases(count: usize) -> String {
    let count = u32::try_from(count).unwrap_or(u32::MAX);
    if uses_slavic_plural() {
        return match slavic_plural(count) {
            SlavicPlural::One => t!("torrents.count.one", count = count).into_owned(),
            SlavicPlural::Few => t!("torrents.count.few", count = count).into_owned(),
            SlavicPlural::Many => t!("torrents.count.many", count = count).into_owned(),
        };
    }

    if count == 1 {
        return t!("torrents.count.one", count = count).into_owned();
    }

    t!("torrents.count.other", count = count).into_owned()
}

/// "45 minutes", a sleep timer's choice.
#[must_use]
pub(crate) fn format_sleep_minutes(count: u32) -> String {
    if uses_slavic_plural() {
        return match slavic_plural(count) {
            SlavicPlural::One => t!("player.sleep.minutes.one", count = count).into_owned(),
            SlavicPlural::Few => t!("player.sleep.minutes.few", count = count).into_owned(),
            SlavicPlural::Many => t!("player.sleep.minutes.many", count = count).into_owned(),
        };
    }

    if count == 1 {
        return t!("player.sleep.minutes.one", count = count).into_owned();
    }

    t!("player.sleep.minutes.other", count = count).into_owned()
}

/// "1 hour", a sleep timer's choice.
#[must_use]
pub(crate) fn format_sleep_hours(count: u32) -> String {
    if uses_slavic_plural() {
        return match slavic_plural(count) {
            SlavicPlural::One => t!("player.sleep.hours.one", count = count).into_owned(),
            SlavicPlural::Few => t!("player.sleep.hours.few", count = count).into_owned(),
            SlavicPlural::Many => t!("player.sleep.hours.many", count = count).into_owned(),
        };
    }

    if count == 1 {
        return t!("player.sleep.hours.one", count = count).into_owned();
    }

    t!("player.sleep.hours.other", count = count).into_owned()
}

fn uses_slavic_plural() -> bool {
    matches!(&*rust_i18n::locale(), "ru" | "uk")
}

enum SlavicPlural {
    One,
    Few,
    Many,
}

fn slavic_plural(n: u32) -> SlavicPlural {
    let n10 = n % 10;
    let n100 = n % 100;

    if n10 == 1 && n100 != 11 {
        return SlavicPlural::One;
    }

    let few_range = (2..=4).contains(&n10);
    let teen = (12..=14).contains(&n100);
    if few_range && !teen {
        return SlavicPlural::Few;
    }

    SlavicPlural::Many
}

#[must_use]
pub(crate) fn status_label(details: &MediaDetails) -> Option<Cow<'static, str>> {
    let key = match details.status.as_deref()? {
        "Rumored" => "media.status.rumored",
        "Planned" => "media.status.planned",
        "In Production" => "media.status.in_production",
        "Post Production" => "media.status.post_production",
        "Released" => "media.status.released",
        "Canceled" => "media.status.canceled",
        "Returning Series" => "media.status.returning_series",
        "Ended" => "media.status.ended",
        "Pilot" => "media.status.pilot",
        _ => return None,
    };

    Some(t!(key))
}

/// Runtime (movies) or season/episode counts (TV), then genres.
#[must_use]
pub(crate) fn detail_bits(details: &MediaDetails) -> Vec<String> {
    let mut bits = Vec::new();
    match details.kind {
        MediaKind::Tv => {
            if let Some(seasons) = details.number_of_seasons.filter(|n| *n > 0) {
                bits.push(format_seasons(seasons));
            }

            if let Some(episodes) = details.number_of_episodes.filter(|n| *n > 0) {
                bits.push(format_episodes(episodes));
            }
        }
        MediaKind::Movie | MediaKind::Person => {
            if let Some(mins) = details.runtime_minutes.filter(|m| *m > 0) {
                bits.push(format_runtime(mins));
            }
        }
    }

    bits.extend(details.genres.iter().take(5).cloned());
    bits
}

/// Abbreviated month name for `1..=12` in the active UI language.
#[must_use]
pub(crate) fn month_abbr(month: usize) -> Option<Cow<'static, str>> {
    match month {
        1 => Some(t!("month.jan")),
        2 => Some(t!("month.feb")),
        3 => Some(t!("month.mar")),
        4 => Some(t!("month.apr")),
        5 => Some(t!("month.may")),
        6 => Some(t!("month.jun")),
        7 => Some(t!("month.jul")),
        8 => Some(t!("month.aug")),
        9 => Some(t!("month.sep")),
        10 => Some(t!("month.oct")),
        11 => Some(t!("month.nov")),
        12 => Some(t!("month.dec")),
        _ => None,
    }
}

/// Format `YYYY-MM-DD` as `22 Oct 2021` / `22 окт 2021`. Other strings pass through.
#[must_use]
pub(crate) fn format_release_date(iso: &str) -> String {
    let mut parts = iso.split('-');
    let Some(year) = parts.next() else {
        return iso.to_owned();
    };

    let Some(month) = parts.next().and_then(|m| m.parse::<usize>().ok()) else {
        return iso.to_owned();
    };

    let Some(day) = parts.next() else {
        return iso.to_owned();
    };

    let Some(month_name) = month_abbr(month) else {
        return iso.to_owned();
    };

    let day = day.trim_start_matches('0');
    format!("{day} {month_name} {year}")
}

#[cfg(test)]
static LOCALE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The locale is one for the whole process: a test that sets it or reads text in it holds this throughout.
#[cfg(test)]
pub(crate) fn lock_locale() -> std::sync::MutexGuard<'static, ()> {
    let locked = LOCALE_LOCK.lock();
    locked.unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_codes_map_to_ui_languages() {
        assert_eq!(language_for_locale("ru-RU"), Some(UiLanguage::Russian));
        assert_eq!(language_for_locale("uk_UA.UTF-8"), Some(UiLanguage::Ukrainian));

        assert_eq!(language_for_locale("en"), Some(UiLanguage::English));
        assert_eq!(language_for_locale("de-DE"), None);
    }

    use cinebox_core::{MediaKind, TmdbId};
    fn restore_en() {
        rust_i18n::set_locale("en");
    }

    #[test]
    fn russian_differs_on_chrome() {
        let _guard = lock_locale();
        rust_i18n::set_locale("en");
        assert_eq!(t!("nav.settings").as_ref(), "Settings");

        rust_i18n::set_locale("ru");
        assert_eq!(t!("nav.settings").as_ref(), "Настройки");
        assert_eq!(t!("media.watch").as_ref(), "Смотреть");
        assert_eq!(t!("search.placeholder").as_ref(), "Поиск");
        assert_eq!(t!("search.actors").as_ref(), "Актёры");
        assert_eq!(month_abbr(10).as_deref(), Some("окт"));

        rust_i18n::set_locale("en");
        assert_eq!(month_abbr(10).as_deref(), Some("Oct"));
        assert_eq!(month_abbr(0).as_deref(), None);
        restore_en();
    }

    #[test]
    fn runtime_and_dates_english() {
        let _guard = lock_locale();
        rust_i18n::set_locale("en");

        assert_eq!(format_runtime(125), "2h\u{a0}5m");
        assert_eq!(format_runtime(60), "1h");
        assert_eq!(format_runtime(9), "9m");
        assert_eq!(format_release_date("2021-10-22"), "22 Oct 2021");
        assert_eq!(format_release_date("2021"), "2021");
        restore_en();
    }

    #[test]
    fn russian_runtime_and_dates() {
        let _guard = lock_locale();
        rust_i18n::set_locale("ru");

        assert_eq!(format_runtime(125), "2\u{a0}ч\u{a0}5\u{a0}мин");
        assert_eq!(format_runtime(60), "1\u{a0}ч");
        assert_eq!(format_runtime(9), "9\u{a0}мин");
        assert_eq!(format_release_date("2021-10-22"), "22 окт 2021");
        assert_eq!(format_seasons(1), "1\u{a0}сезон");
        assert_eq!(format_seasons(2), "2\u{a0}сезона");
        assert_eq!(format_seasons(5), "5\u{a0}сезонов");
        assert_eq!(format_episodes(21), "21\u{a0}серия");
        assert_eq!(format_episodes(22), "22\u{a0}серии");
        assert_eq!(format_episodes(11), "11\u{a0}серий");

        restore_en();
    }

    #[test]
    fn ukrainian_runtime_and_dates() {
        let _guard = lock_locale();
        rust_i18n::set_locale("uk");

        assert_eq!(t!("nav.settings").as_ref(), "Налаштування");
        assert_eq!(format_runtime(125), "2\u{a0}год\u{a0}5\u{a0}хв");
        assert_eq!(format_runtime(60), "1\u{a0}год");
        assert_eq!(format_runtime(9), "9\u{a0}хв");
        assert_eq!(format_release_date("2021-10-22"), "22 жов 2021");
        assert_eq!(format_seasons(1), "1\u{a0}сезон");
        assert_eq!(format_seasons(2), "2\u{a0}сезони");
        assert_eq!(format_seasons(5), "5\u{a0}сезонів");
        assert_eq!(format_episodes(21), "21\u{a0}серія");
        assert_eq!(format_episodes(22), "22\u{a0}серії");
        assert_eq!(format_episodes(11), "11\u{a0}серій");

        restore_en();
    }

    #[test]
    fn detail_bits_english() {
        let _guard = lock_locale();
        rust_i18n::set_locale("en");

        let details = MediaDetails {
            id: TmdbId::new(1),
            kind: MediaKind::Movie,
            title: String::from("Dune"),
            original_title: None,
            romanized_title: None,
            imdb_id: None,
            original_language: None,
            tagline: None,
            overview: None,
            year: Some(2021),
            released: Some(String::from("2021-10-22")),
            status: Some(String::from("Released")),
            runtime_minutes: Some(155),
            number_of_seasons: None,
            number_of_episodes: None,
            certification: None,
            vote: Some(8.1),
            budget: None,
            genre_ids: Vec::new(),
            genres: vec![String::from("Sci-Fi"), String::from("Adventure")],
            countries: vec![String::from("United States")],
            poster_path: None,
            backdrop_path: None,
            directors: Vec::new(),
            cast: Vec::new(),
            collection: Vec::new(),
            recommendations: Vec::new(),
            similar: Vec::new(),
            trailers: Vec::new(),
        };

        assert_eq!(detail_bits(&details), vec!["2h\u{a0}35m", "Sci-Fi", "Adventure"]);

        let tv = MediaDetails {
            kind: MediaKind::Tv,
            runtime_minutes: Some(47),
            number_of_seasons: Some(5),
            number_of_episodes: Some(62),
            ..details
        };

        assert_eq!(detail_bits(&tv), vec!["5\u{a0}seasons", "62\u{a0}episodes", "Sci-Fi", "Adventure"]);

        restore_en();
    }

    #[test]
    fn status_label_translations() {
        let _guard = lock_locale();
        let details = |status: &str| MediaDetails {
            id: TmdbId::new(1),
            kind: MediaKind::Movie,
            title: String::from("Dune"),
            original_title: None,
            romanized_title: None,
            imdb_id: None,
            original_language: None,
            tagline: None,
            overview: None,
            year: None,
            released: None,
            status: Some(String::from(status)),
            runtime_minutes: None,
            number_of_seasons: None,
            number_of_episodes: None,
            certification: None,
            vote: None,
            budget: None,
            genre_ids: Vec::new(),
            genres: Vec::new(),
            countries: Vec::new(),
            poster_path: None,
            backdrop_path: None,
            directors: Vec::new(),
            cast: Vec::new(),
            collection: Vec::new(),
            recommendations: Vec::new(),
            similar: Vec::new(),
            trailers: Vec::new(),
        };

        rust_i18n::set_locale("en");
        assert_eq!(status_label(&details("Released")).as_deref(), Some("Released"));
        assert_eq!(status_label(&details("Returning Series")).as_deref(), Some("Ongoing"));

        assert_eq!(status_label(&details("Unknown")).as_deref(), None);
        let no_status = MediaDetails { status: None, ..details("Released") };

        assert_eq!(status_label(&no_status).as_deref(), None);
        rust_i18n::set_locale("ru");

        assert_eq!(status_label(&details("Released")).as_deref(), Some("Вышел"));
        assert_eq!(status_label(&details("Returning Series")).as_deref(), Some("Выходит"));

        restore_en();
    }
}
