use std::borrow::Cow;

use cinebox_core::{
    CacheHit, CacheKey, CatalogItem, CreditPerson, KIND_MEDIA, LibraryMark, MediaDetails, MediaKind, TmdbId,
    format_money, language_key, media_cache_id, media_ttl, tmdb_image_url,
};
use egui::{Atom, Color32, Context, Direction, Id, Layout, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::{ICON_LOCAL_MOVIES, ICON_PLAY_CIRCLE};
use rust_i18n::t;

use super::gate;
use crate::app::nav::{MediaRef, NavAction};
use crate::i18n::errors::UserError;
use crate::platform::{self, Compact};
use crate::screens::play::WatchCard;
use crate::services::Services;
use crate::services::images::ImageSlot;
use crate::services::jobs;
use crate::theme::Theme;
use crate::widgets::button::ExpandingIcon;
use crate::widgets::heading;
use crate::widgets::lists::{self, MenuPick};
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::poster::{ShelfFit, TileLook, Wrap};
use crate::widgets::text;
use crate::widgets::{self, flyout, focus, intro, poster, scroll, skeleton};

use super::source_popup::{SourcePick, SourcePopup};
use super::trailers::TrailersModal;

const WATCH_BTN_SIZE: Vec2 = vec2(176.0, 46.0);

/// Year/country header and the "Details" heading share this size; both are
/// local to the hero so `theme.text_section` stays untouched for every other
/// screen (home shelf titles, person credits, settings, torrents, trailers).
const HERO_LABEL_SIZE: f32 = 19.0;
/// Tagline size; local so `theme.text_subtitle` keeps its size everywhere
/// else (player overlay, trailers modal, rating pill, Watch/Trailer buttons).
const HERO_TAGLINE_SIZE: f32 = 22.0;
/// Overview body size; local so `theme.text_label` keeps its size on the
/// torrents list and settings screens.
const HERO_OVERVIEW_SIZE: f32 = 18.0;
/// Minimum breathing room above and below the rating/bits group when it is
/// centered between the tagline and the Watch/Trailers buttons.
const MIN_META_GAP: f32 = 12.0;
/// Gap between the rating pill row and the runtime/genres line beneath it.
const RATING_BITS_GAP: f32 = 8.0;

/// The hero poster of an upright phone, beside a column of text about as wide.
const NARROW_POSTER: Vec2 = vec2(120.0, 180.0);
/// Between the hero's poster and its text column, and between stacked blocks.
const NARROW_GAP: f32 = 16.0;
/// Between the wide hero's head line and its title.
const WIDE_NAMES_GAP: f32 = 6.0;
/// Between the buttons under the hero on an upright phone.
const NARROW_BUTTON_GAP: f32 = 12.0;
/// Above and below the hero of a phone on its side, inside the page.
const SHORT_HERO_ROOM: f32 = 24.0;
/// A phone on its side never shrinks the poster below this, however short the screen.
const SHORT_POSTER_MIN_H: f32 = 180.0;
/// Poster height to width.
const POSTER_ASPECT: f32 = 1.5;

/// Cards across an upright phone in a row of people or titles; the part of
/// the last one shows that the row scrolls.
const NARROW_CARDS_SHOWN: f32 = 3.3;
/// Between the cards of a row.
const CARD_GAP: f32 = 12.0;
/// Person card at the TV and desktop scale of 1.
const PERSON_TILE_W: f32 = 100.0;
const PERSON_PHOTO: Vec2 = vec2(100.0, 150.0);
const CARD_CAPTION_GAP: f32 = 4.0;
const CARD_LINE_GAP: f32 = 2.0;

type DetailsCache = super::swr::Cached<Box<MediaDetails>, CacheHit<Box<MediaDetails>>>;

#[derive(Default)]
pub(crate) struct MediaScreen {
    kind: Option<MediaKind>,
    id: Option<TmdbId>,
    preview: Option<CatalogItem>,
    cache: DetailsCache,
    intro_at: Option<f64>,
    intro_from: IntroFrom,
    pending_intro: bool,
    is_scroll_reset: bool,
    trailers: TrailersModal,
    sources: SourcePopup,
    /// List popover anchor while it is open; follows the button as the page scrolls.
    lists_anchor: Option<Rect>,
}

/// What the hero grows from as the page opens.
#[derive(Clone, Copy, Default)]
enum IntroFrom {
    /// The catalog tile that was opened.
    #[default]
    Tile,
    /// The torrents page's smaller hero, on Back from it.
    Torrents,
}

/// Poster and text sizes of the hero at a point of its intro.
#[derive(Clone, Copy)]
struct HeroSizes {
    poster: Vec2,
    title: f32,
    head: f32,
}

impl HeroSizes {
    fn at(theme: &Theme, from: IntroFrom, page: PageSize, t: f32) -> Self {
        let start = Self::start(theme, from, page.compact);
        let end = Self::end(theme, page);
        let poster_width = intro::lerp(start.poster.x, end.poster.x, t);
        let poster_height = intro::lerp(start.poster.y, end.poster.y, t);
        let poster = vec2(poster_width, poster_height);

        Self { poster, title: intro::lerp(start.title, end.title, t), head: intro::lerp(start.head, end.head, t) }
    }

    /// The grown hero.
    fn end(theme: &Theme, page: PageSize) -> Self {
        let poster = hero_poster(theme, page.compact, page.height);
        match page.compact {
            None => Self { poster, title: theme.text_hero, head: HERO_LABEL_SIZE },
            Some(Compact::Narrow) => Self { poster, title: theme.text_display, head: theme.text_small },
            Some(Compact::Short) => Self { poster, title: theme.text_person, head: theme.text_section },
        }
    }

    fn start(theme: &Theme, from: IntroFrom, compact: Option<Compact>) -> Self {
        match from {
            IntroFrom::Tile => {
                Self { poster: vec2(theme.tile_w, theme.tile_h), title: theme.text_small, head: theme.text_caption }
            }
            IntroFrom::Torrents => {
                let head = super::torrents::head_sizes(theme, compact);
                Self { poster: head.poster, title: head.title, head: head.head }
            }
        }
    }
}

/// The screen the page lays out for.
#[derive(Clone, Copy)]
struct PageSize {
    compact: Option<Compact>,
    /// Height of the page on screen.
    height: f32,
}

/// The grown hero poster; on a phone on its side it fits the page's height
/// `page_h` with the Watch button beside it. Also where the torrents page's
/// own intro starts from.
#[must_use]
pub(crate) fn hero_poster(theme: &Theme, compact: Option<Compact>, page_h: f32) -> Vec2 {
    match compact {
        None => vec2(theme.poster_w, theme.poster_h),
        Some(Compact::Narrow) => NARROW_POSTER,
        Some(Compact::Short) => {
            let height = (page_h - SHORT_HERO_ROOM).clamp(SHORT_POSTER_MIN_H, theme.poster_h);
            vec2(height / POSTER_ASPECT, height)
        }
    }
}

/// Where the page stands this frame: how far the hero has grown, and whether
/// it jumps back to the top.
#[derive(Clone, Copy)]
struct PageLayout {
    sizes: HeroSizes,
    is_scroll_reset: bool,
    compact: Option<Compact>,
}

/// What the page asked for this frame.
#[derive(Default)]
struct PageOut {
    action: Option<NavAction>,
    open_trailers: bool,
    toggle_lists: bool,
    lists_button: Option<Rect>,
    watch_button: Option<Id>,
}

/// A titled, horizontally scrolled row of cards.
struct CardRow<'a, T> {
    title: &'a str,
    salt: &'static str,
    items: &'a [T],
}

impl MediaScreen {
    pub(crate) fn ready(&mut self) -> Option<&MediaDetails> {
        loaded(&mut self.cache)
    }

    pub(crate) fn seed(&mut self, item: CatalogItem) {
        if self.kind != Some(item.kind) || self.id != Some(item.id) {
            self.cache.reset();
        }
        self.kind = Some(item.kind);
        self.id = Some(item.id);
        self.preview = Some(item);
        self.intro_from = IntroFrom::Tile;
        self.pending_intro = true;
        self.is_scroll_reset = true;
        self.lists_anchor = None;
        let _ = self.trailers.close();
        let _ = self.sources.close();
    }

    /// The hero grows back from the torrents page's, the reverse of its intro.
    pub(crate) fn back_from_torrents(&mut self) {
        self.intro_from = IntroFrom::Torrents;
        self.pending_intro = true;
    }

    pub(crate) fn take_play(&mut self) -> Option<crate::screens::play::PlayRequest> {
        self.trailers.take_play()
    }

    pub(crate) fn on_back(&mut self) -> bool {
        if self.sources.close() {
            return true;
        }

        if self.lists_anchor.take().is_some() {
            return true;
        }

        self.trailers.close()
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme, media: MediaRef) -> Option<NavAction> {
        if let Some(problem) = gate::tmdb_key_problem(&svc.settings) {
            return gate::tmdb_key(ui, theme, problem);
        }

        let MediaRef { kind, id } = media;
        let now = ui.input(|i| i.time);
        if self.kind != Some(kind) || self.id != Some(id) {
            self.kind = Some(kind);
            self.id = Some(id);
            self.cache.reset();
            self.is_scroll_reset = true;
            self.lists_anchor = None;
            let _ = self.trailers.close();
            let _ = self.sources.close();

            let is_different = self.preview.as_ref().is_none_or(|item| item.kind != kind || item.id != id);

            if is_different {
                self.preview = None;
            }
        }

        self.cache.sync_lang(svc.settings.general.language);

        let lang = language_key(Some(svc.settings.general.language.tmdb_code())).to_owned();
        let disk_db = svc.db.clone();
        let hydrated = self.cache.hydrate(async move {
            let db = disk_db?;
            let cache_id = media_cache_id(kind, id);
            let hit = db
                .get_json::<MediaDetails>(CacheKey { language: &lang, kind: KIND_MEDIA, id: &cache_id })
                .await
                .ok()
                .flatten()?;

            let mut value = hit.value;
            value.apply_typography();

            Some(CacheHit { value: Box::new(value), fetched_at: hit.fetched_at })
        });
        self.start_intro_if_pending(now);

        let layout = self.layout(ui, theme, now);
        if !hydrated {
            if let Some(item) = self.preview.as_ref() {
                self.is_scroll_reset = false;
                loading(ui, svc, theme, layout, item);
            } else {
                widgets::page_spinner(ui, theme);
            }
            ui.ctx().request_repaint();
            return None;
        }

        let tmdb = svc.tmdb_ctx();
        let db = svc.db.clone();
        let has_sources = svc.plugins.has_sources();
        let fresh = self.cache.disk.as_ref().is_some_and(|card| is_current(card, has_sources));
        let outcome = self.cache.resolve(fresh, move || jobs::load_media(tmdb, kind, id, db));

        if outcome.in_flight {
            ui.ctx().request_repaint();
        }

        let mut retry = false;
        let mut out = match outcome.view {
            super::swr::Swr::Live => match self.cache.bind.read() {
                Some(Ok(details)) => {
                    self.is_scroll_reset = false;
                    ready(ui, details, svc, theme, layout)
                }
                _ => PageOut::default(),
            },
            super::swr::Swr::Disk => match self.cache.disk.as_ref() {
                Some(hit) => {
                    self.is_scroll_reset = false;
                    ready(ui, &hit.value, svc, theme, layout)
                }
                None => PageOut::default(),
            },
            super::swr::Swr::Failed => {
                let error = UserError::from_read(self.cache.bind.read().as_ref());
                let choice = error_page(ui, theme, &error);
                retry = choice == Some(ErrorChoice::Retry);
                PageOut { action: choice.and_then(ErrorChoice::nav), ..PageOut::default() }
            }
            super::swr::Swr::Pending => {
                if let Some(item) = self.preview.as_ref() {
                    self.is_scroll_reset = false;
                    loading(ui, svc, theme, layout, item);
                } else {
                    widgets::page_spinner(ui, theme);
                }

                PageOut::default()
            }
        };

        if retry {
            self.cache.retry();
        }

        if out.open_trailers {
            self.open_trailers_from_details();
        }

        out.action = self.offer_sources(svc, out.action);

        self.lists_popover(ui, svc, theme, &out);

        self.trailers.poll();

        let trailers_action = self.trailers.show(ui.ctx(), svc, theme);

        let source_pick = self.sources.show(ui.ctx(), svc, theme);
        let source_action = source_pick.map(|pick| picked_action(ui.ctx(), pick, out.watch_button));

        out.action.or(trailers_action).or(source_action)
    }

    fn offer_sources(&mut self, svc: &Services, action: Option<NavAction>) -> Option<NavAction> {
        let is_watch = action == Some(NavAction::WatchTorrents);
        if !is_watch || !svc.plugins.has_sources() {
            return action;
        }

        let Some(details) = loaded(&mut self.cache) else { return action };

        self.sources.open(svc, details);

        None
    }

    fn open_trailers_from_details(&mut self) {
        let packed = self.ready().map(|details| {
            let card = WatchCard::from_details(details);

            (card, details.backdrop_path.clone(), details.trailers.clone())
        });

        let Some((card, backdrop_path, items)) = packed else {
            return;
        };

        self.trailers.open(card, backdrop_path, items);
    }

    fn lists_popover(&mut self, ui: &Ui, svc: &mut Services, theme: &Theme, hero: &PageOut) {
        if hero.toggle_lists {
            self.lists_anchor = match self.lists_anchor {
                Some(_) => None,
                None => hero.lists_button,
            };
        }

        let Some(anchor) = self.lists_anchor.and(hero.lists_button) else {
            self.lists_anchor = None;
            return;
        };
        self.lists_anchor = Some(anchor);

        let Some(card) = self.ready().map(WatchCard::from_details) else {
            return;
        };

        let mark = svc.library_mark(card.kind, card.id);
        let mut pick = None;
        let placement = flyout::Placement { id: "cinebox-media-lists", anchor, width: lists::menu_width() };
        let out = flyout::show_below(ui.ctx(), theme, placement, |ui, theme| pick = lists::menu(ui, theme, mark));

        match pick {
            Some(MenuPick::Status(status)) => {
                svc.set_list_status(&card, status);
                self.lists_anchor = None;
            }
            Some(MenuPick::Liked(liked)) => svc.set_liked(&card, liked),
            Some(MenuPick::Clear) => {
                svc.set_list_status(&card, None);
                svc.set_liked(&card, false);
                self.lists_anchor = None;
            }
            None if out.dismissed => self.lists_anchor = None,
            None => {}
        }
    }

    /// The page's sizes this frame, the hero's on their way in from the tile.
    fn layout(&self, ui: &Ui, theme: &Theme, now: f64) -> PageLayout {
        let compact = platform::compact(ui.ctx());
        let page = PageSize { compact, height: ui.available_height() };
        let sizes = HeroSizes::at(theme, self.intro_from, page, intro::t(self.intro_at, now));
        if intro::running(self.intro_at, now) {
            ui.ctx().request_repaint();
        }

        PageLayout { sizes, is_scroll_reset: self.is_scroll_reset, compact }
    }

    fn start_intro_if_pending(&mut self, now: f64) {
        if self.pending_intro {
            self.intro_at = Some(now);
            self.pending_intro = false;
        }
    }
}

impl super::LiveTmdb for MediaScreen {
    fn forget_live(&mut self) {
        self.cache.forget_live();
    }
}

fn loaded(cache: &mut DetailsCache) -> Option<&MediaDetails> {
    if let Some(Ok(details)) = cache.bind.read() {
        return Some(details);
    }

    cache.disk.as_ref().map(|hit| hit.value.as_ref())
}

// Plugins look a title up by its IMDb id, which cards cached by older versions lack.
fn is_current(card: &CacheHit<Box<MediaDetails>>, has_sources: bool) -> bool {
    let lacks_imdb_id = has_sources && card.value.imdb_id.is_none();

    !lacks_imdb_id && card.is_fresh(media_ttl(&card.value))
}

fn picked_action(ctx: &Context, pick: SourcePick, watch_button: Option<Id>) -> NavAction {
    // The app keeps the focused widget for Back, and the picked row will not be there.
    if let Some(watch) = watch_button.filter(|_| platform::profile(ctx).is_directional()) {
        ctx.memory_mut(|memory| memory.request_focus(watch));
    }

    match pick {
        SourcePick::Torrents => NavAction::WatchTorrents,
        SourcePick::Plugin(picked) => NavAction::WatchSource(picked),
        SourcePick::Settings(page) => NavAction::OpenSettingsAt(page),
    }
}

fn ready(ui: &mut Ui, details: &MediaDetails, svc: &Services, theme: &Theme, layout: PageLayout) -> PageOut {
    if layout.compact == Some(Compact::Narrow) {
        return ready_narrow(ui, details, svc, theme, layout);
    }

    let mut out = PageOut::default();
    let head = details.head_line();
    let card = Hero {
        kind: details.kind,
        id: details.id,
        poster_path: details.poster_path.as_deref(),
        title: &details.title,
        head: &head,
        sizes: layout.sizes,
    };

    scroll_page(ui, details.kind, details.id, layout.is_scroll_reset, |ui| {
        ui.add_space(12.0);
        hero(ui, svc, theme, &card, |ui, col_top| {
            let column_bottom = col_top + layout.sizes.poster.y;

            if let Some(tagline) = details.tagline.as_deref() {
                ui.label(text::plain(tagline, HERO_TAGLINE_SIZE, theme.title));
            }

            rating_group(ui, details, theme, column_bottom);

            let gap_after = (column_bottom - ui.cursor().top() - WATCH_BTN_SIZE.y).max(MIN_META_GAP);
            ui.add_space(gap_after);
            hero_buttons(ui, details, svc, theme, &mut out);
        });

        if let Some(overview) = details.overview.as_deref() {
            ui.add_space(16.0);
            // A phone on its side may be narrower than the overview's measure.
            let room = ui.available_width();
            let max_w = if layout.compact.is_some() { theme.overview_max_w.min(room) } else { theme.overview_max_w };
            ui.vertical(|ui| {
                ui.set_max_width(max_w);
                ui.label(text::title(theme, t!("media.in_detail").as_ref(), HERO_LABEL_SIZE));
                ui.label(text::plain(overview, HERO_OVERVIEW_SIZE, theme.body));
            });
        }

        ui.add_space(28.0);
        facts(ui, details, theme);
        if !details.directors.is_empty() {
            let title = t!("media.directors");
            let row = CardRow { title: title.as_ref(), salt: "media-directors", items: &details.directors };
            out.action = people(ui, &row, svc, theme).or(out.action.take());
        }

        if !details.cast.is_empty() {
            let title = t!("media.cast");
            let row = CardRow { title: title.as_ref(), salt: "media-cast", items: &details.cast };
            out.action = people(ui, &row, svc, theme).or(out.action.take());
        }

        let collection = t!("media.collection");
        let recommendations = t!("media.recommendations");
        let similar = t!("media.similar");
        let rows = [
            CardRow { title: collection.as_ref(), salt: "media-collection", items: &details.collection },
            CardRow { title: recommendations.as_ref(), salt: "media-recommendations", items: &details.recommendations },
            CardRow { title: similar.as_ref(), salt: "media-similar", items: &details.similar },
        ];

        for row in &rows {
            out.action = shelf(ui, row, svc, theme).or(out.action.take());
        }
    });

    out
}

/// Rating pill and runtime/genres line, centered between the tagline and the
/// buttons that end at `column_bottom`.
fn rating_group(ui: &mut Ui, details: &MediaDetails, theme: &Theme, column_bottom: f32) {
    let vote = details.vote.filter(|v| *v > 0.0);
    let cert = details.certification.as_deref().filter(|s| !s.is_empty());
    let status = crate::i18n::status_label(details);
    let has_rating = vote.is_some() || cert.is_some() || status.is_some();

    let bits = crate::i18n::detail_bits(details);
    let has_bits = !bits.is_empty();

    if !has_rating && !has_bits {
        return;
    }

    let rating_h = if has_rating { widgets::rating::row_height(ui, theme) } else { 0.0 };
    let bits_h = if has_bits { ui.ctx().fonts_mut(|f| f.row_height(&theme.ui_font(theme.text_section))) } else { 0.0 };
    let inner_gap = if has_rating && has_bits { RATING_BITS_GAP } else { 0.0 };

    let group_h = rating_h + inner_gap + bits_h;
    let remaining = column_bottom - ui.cursor().top() - WATCH_BTN_SIZE.y - group_h;
    ui.add_space((remaining / 2.0).max(MIN_META_GAP));

    if has_rating {
        widgets::rating::row(ui, theme, vote, status.as_deref(), cert);
    }

    if has_rating && has_bits {
        ui.add_space(RATING_BITS_GAP);
    }

    if has_bits {
        ui.label(text::plain(bits.join(" | "), theme.text_section, theme.title));
    }
}

/// Watch, Trailers and the lists button, one D-pad group.
fn hero_buttons(ui: &mut Ui, details: &MediaDetails, svc: &Services, theme: &Theme, out: &mut PageOut) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let watch = watch_button(ui, theme);
        if watch.clicked() {
            out.action = Some(NavAction::WatchTorrents);
        }

        out.watch_button = Some(watch.id);
        let mut members = vec![watch.id];

        if !details.trailers.is_empty() {
            let trailers = trailers_button(ui, theme);
            out.open_trailers = trailers.clicked();
            members.push(trailers.id);
        }

        let mark = svc.library_mark(details.kind, details.id);
        let lists = lists_button(ui, theme, mark);
        out.toggle_lists = lists.clicked();
        out.lists_button = Some(lists.rect);
        members.push(lists.id);

        // Coming from the bar above or the page below, the D-pad lands on Watch.
        focus::group(ui.ctx(), members, watch.id);
    });
}

fn loading(ui: &mut Ui, svc: &Services, theme: &Theme, layout: PageLayout, item: &CatalogItem) {
    if layout.compact == Some(Compact::Narrow) {
        loading_narrow(ui, svc, theme, layout, item);
        return;
    }

    let year = item.year.map_or_else(|| String::from("—"), |year| year.to_string());
    let card = Hero {
        kind: item.kind,
        id: item.id,
        poster_path: item.poster_path.as_deref(),
        title: &item.title,
        head: &year,
        sizes: layout.sizes,
    };

    let pulse = skeleton::pulse(ui);
    scroll_page(ui, item.kind, item.id, layout.is_scroll_reset, |ui| {
        ui.add_space(12.0);
        hero(ui, svc, theme, &card, |ui, col_top| {
            ui.add_space(8.0);
            skeleton::bar(ui, theme, 280.0, 16.0, pulse);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                skeleton::bar(ui, theme, 72.0, 32.0, pulse);
                skeleton::bar(ui, theme, 48.0, 32.0, pulse);
            });

            ui.add_space(10.0);
            skeleton::bar(ui, theme, 220.0, 14.0, pulse);

            let used = ui.cursor().top() - col_top;
            let gap = (layout.sizes.poster.y - used - WATCH_BTN_SIZE.y).max(12.0);

            ui.add_space(gap);
            skeleton::bar(ui, theme, WATCH_BTN_SIZE.x, WATCH_BTN_SIZE.y, pulse);
        });

        ui.add_space(16.0);
        skeleton::bar(ui, theme, 120.0, 16.0, pulse);
        ui.add_space(8.0);

        skeleton::bar(ui, theme, theme.overview_max_w.min(ui.available_width()), 14.0, pulse);

        ui.add_space(6.0);
        skeleton::bar(ui, theme, theme.overview_max_w.min(ui.available_width()) * 0.85, 14.0, pulse);

        ui.add_space(6.0);
        skeleton::bar(ui, theme, theme.overview_max_w.min(ui.available_width()) * 0.7, 14.0, pulse);

        ui.add_space(28.0);
        ui.horizontal(|ui| {
            skeleton::bar(ui, theme, 88.0, 36.0, pulse);
            ui.add_space(24.0);
            skeleton::bar(ui, theme, 88.0, 36.0, pulse);
            ui.add_space(24.0);
            skeleton::bar(ui, theme, 120.0, 36.0, pulse);
        });

        ui.add_space(16.0);
        skeleton::bar(ui, theme, 80.0, 16.0, pulse);
        ui.add_space(8.0);

        let scale = poster::card_scale(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for _ in 0..5 {
                skeleton::poster(ui, theme, vec2(100.0, 150.0) * scale, pulse);
            }
        });
    });
}

/// The page on an upright phone: the poster beside the title, everything
/// else stacked at the full width under it.
fn ready_narrow(ui: &mut Ui, details: &MediaDetails, svc: &Services, theme: &Theme, layout: PageLayout) -> PageOut {
    let mut out = PageOut::default();
    let head = details.head_line();
    let bits = crate::i18n::detail_bits(details);
    let card = Hero {
        kind: details.kind,
        id: details.id,
        poster_path: details.poster_path.as_deref(),
        title: &details.title,
        head: &head,
        sizes: layout.sizes,
    };

    scroll_page(ui, details.kind, details.id, layout.is_scroll_reset, |ui| {
        ui.add_space(NARROW_BUTTON_GAP);
        narrow_hero(ui, svc, theme, &card, |ui| {
            if bits.is_empty() {
                return;
            }

            ui.add_space(RATING_BITS_GAP);
            ui.label(text::row_title(theme, bits.join(" | ")));
        });

        narrow_rating(ui, details, theme);
        if let Some(tagline) = details.tagline.as_deref() {
            ui.add_space(NARROW_BUTTON_GAP);
            ui.label(text::plain(tagline, theme.text_label, theme.title));
        }

        ui.add_space(NARROW_GAP);
        narrow_buttons(ui, details, svc, theme, &mut out);

        if let Some(overview) = details.overview.as_deref() {
            ui.add_space(NARROW_GAP);
            let heading = RichText::new(t!("media.in_detail").as_ref()).font(theme.title_font(theme.text_subtitle));
            ui.label(heading.color(theme.title));
            ui.label(text::plain(overview, theme.text_label, theme.body));
        }

        ui.add_space(NARROW_GAP);
        facts_grid(ui, details, theme);

        let size = CardSize::narrow(theme, ui.available_width());
        let directors = t!("media.directors");
        let cast = t!("media.cast");
        let people_rows = [
            CardRow { title: directors.as_ref(), salt: "media-directors", items: &details.directors },
            CardRow { title: cast.as_ref(), salt: "media-cast", items: &details.cast },
        ];

        for row in people_rows.iter().filter(|row| !row.items.is_empty()) {
            let heading_top = ui.cursor().top();
            heading::section(ui, theme, row.title);
            let cards = PersonRow { size, heading_top };
            out.action = person_cards(ui, row, svc, theme, cards).or(out.action.take());
        }

        let collection = t!("media.collection");
        let recommendations = t!("media.recommendations");
        let similar = t!("media.similar");
        let title_rows = [
            CardRow { title: collection.as_ref(), salt: "media-collection", items: &details.collection },
            CardRow { title: recommendations.as_ref(), salt: "media-recommendations", items: &details.recommendations },
            CardRow { title: similar.as_ref(), salt: "media-similar", items: &details.similar },
        ];

        for row in &title_rows {
            out.action = shelf(ui, row, svc, theme).or(out.action.take());
        }
    });

    out
}

/// [`loading`] in the layout of [`ready_narrow`].
fn loading_narrow(ui: &mut Ui, svc: &Services, theme: &Theme, layout: PageLayout, item: &CatalogItem) {
    const OVERVIEW_LINES: [f32; 3] = [1.0, 0.85, 0.7];
    const CARDS: u8 = 4;

    let year = item.year.map_or_else(|| String::from("—"), |year| year.to_string());
    let card = Hero {
        kind: item.kind,
        id: item.id,
        poster_path: item.poster_path.as_deref(),
        title: &item.title,
        head: &year,
        sizes: layout.sizes,
    };

    let pulse = skeleton::pulse(ui);
    scroll_page(ui, item.kind, item.id, layout.is_scroll_reset, |ui| {
        ui.add_space(NARROW_BUTTON_GAP);
        narrow_hero(ui, svc, theme, &card, |ui| {
            ui.add_space(RATING_BITS_GAP);
            let bits_w = ui.available_width() * 0.8;
            skeleton::bar(ui, theme, bits_w, 14.0, pulse);
        });

        ui.add_space(NARROW_BUTTON_GAP);
        let rating_h = widgets::rating::row_height(ui, theme);
        ui.horizontal(|ui| {
            skeleton::bar(ui, theme, 72.0, rating_h, pulse);
            skeleton::bar(ui, theme, 48.0, rating_h, pulse);
        });

        let width = ui.available_width();
        ui.add_space(NARROW_GAP);
        skeleton::bar(ui, theme, width, WATCH_BTN_SIZE.y, pulse);
        ui.add_space(NARROW_BUTTON_GAP);
        skeleton::bar(ui, theme, width, WATCH_BTN_SIZE.y, pulse);

        ui.add_space(NARROW_GAP);
        skeleton::bar(ui, theme, 120.0, 16.0, pulse);
        ui.add_space(8.0);
        for share in OVERVIEW_LINES {
            skeleton::bar(ui, theme, width * share, 14.0, pulse);
            ui.add_space(6.0);
        }

        ui.add_space(NARROW_GAP);
        ui.columns(2, |columns| {
            for column in columns {
                skeleton::bar(column, theme, 64.0, 13.0, pulse);
                skeleton::bar(column, theme, 96.0, 16.0, pulse);
            }
        });

        ui.add_space(NARROW_GAP);
        skeleton::bar(ui, theme, 80.0, 16.0, pulse);
        ui.add_space(8.0);

        let size = CardSize::narrow(theme, width);
        let pad = theme.ring_pad();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = CARD_GAP + pad * 2.0;
            ui.add_space(pad);
            for _ in 0..CARDS {
                skeleton::poster(ui, theme, size.photo, pulse);
            }
        });
    });
}

/// The poster with the head line and the title beside it, and under them
/// what `meta` adds.
fn narrow_hero(ui: &mut Ui, svc: &Services, theme: &Theme, hero: &Hero<'_>, meta: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = NARROW_GAP;
        paint_hero_poster(ui, svc, theme, hero);

        let col_w = ui.available_width();
        ui.vertical(|ui| {
            ui.set_width(col_w);
            heading::names(ui, theme, &hero.names(heading::NAMES_GAP));
            meta(ui);
        });
    });
}

/// The rating pills at the full width: beside the poster they would not fit.
fn narrow_rating(ui: &mut Ui, details: &MediaDetails, theme: &Theme) {
    let vote = details.vote.filter(|v| *v > 0.0);
    let cert = details.certification.as_deref().filter(|s| !s.is_empty());
    let status = crate::i18n::status_label(details);
    if vote.is_none() && cert.is_none() && status.is_none() {
        return;
    }

    ui.add_space(NARROW_BUTTON_GAP);
    widgets::rating::row(ui, theme, vote, status.as_deref(), cert);
}

/// Watch across the page; Trailers and the lists button share the row under it.
fn narrow_buttons(ui: &mut Ui, details: &MediaDetails, svc: &Services, theme: &Theme, out: &mut PageOut) {
    let width = ui.available_width();
    let justified = Layout::centered_and_justified(Direction::LeftToRight);
    let watch_size = vec2(width, WATCH_BTN_SIZE.y);
    let watch = ui.allocate_ui_with_layout(watch_size, justified, |ui| watch_button(ui, theme)).inner;
    if watch.clicked() {
        out.action = Some(NavAction::WatchTorrents);
    }

    out.watch_button = Some(watch.id);
    let mut members = vec![watch.id];
    let has_trailers = !details.trailers.is_empty();
    let count = if has_trailers { 2.0 } else { 1.0 };
    let gaps = NARROW_BUTTON_GAP * (count - 1.0);
    let button = vec2((width - gaps) / count, WATCH_BTN_SIZE.y);

    ui.add_space(NARROW_BUTTON_GAP);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = NARROW_BUTTON_GAP;
        if has_trailers {
            let label = t!("media.trailers");
            let (icon, tint) = (ICON_LOCAL_MOVIES, theme.title);
            let face = ButtonFace { icon, label: label.as_ref(), tint, is_selected: false };
            let trailers = ui.allocate_ui_with_layout(button, justified, |ui| labeled_button(ui, theme, &face)).inner;
            out.open_trailers = trailers.clicked();
            members.push(trailers.id);
        }

        let mark = svc.library_mark(details.kind, details.id);
        let label = lists_label(mark);
        let face = ButtonFace {
            icon: lists::button_icon(mark),
            label: label.as_ref(),
            tint: lists_tint(theme, mark),
            is_selected: !mark.is_empty(),
        };
        let lists = ui.allocate_ui_with_layout(button, justified, |ui| labeled_button(ui, theme, &face)).inner;
        out.toggle_lists = lists.clicked();
        out.lists_button = Some(lists.rect);
        members.push(lists.id);
    });

    focus::group(ui.ctx(), members, watch.id);
}

/// What a button with an icon and a label shows.
struct ButtonFace<'a> {
    icon: MaterialIcon,
    label: &'a str,
    tint: Color32,
    is_selected: bool,
}

/// On touch there is no hover to unfold an [`ExpandingIcon`], so the label shows from the start.
fn labeled_button(ui: &mut Ui, theme: &Theme, face: &ButtonFace<'_>) -> egui::Response {
    let glyph = face.icon.rich_text().size(theme.text_cta_icon).color(face.tint);
    let opts = widgets::button::Opts::secondary(vec2(0.0, WATCH_BTN_SIZE.y)).selected(face.is_selected);

    widgets::button::glyph_label(ui, theme, glyph, face.label, opts)
}

struct Hero<'a> {
    kind: MediaKind,
    id: TmdbId,
    poster_path: Option<&'a str>,
    title: &'a str,
    head: &'a str,
    sizes: HeroSizes,
}

impl Hero<'_> {
    fn names(&self, gap: f32) -> heading::Names<'_> {
        let HeroSizes { head: head_size, title: title_size, .. } = self.sizes;

        heading::Names { head: self.head, title: self.title, head_size, title_size, gap }
    }
}

fn hero(ui: &mut Ui, svc: &Services, theme: &Theme, hero: &Hero<'_>, meta: impl FnOnce(&mut Ui, f32)) {
    ui.horizontal(|ui| {
        paint_hero_poster(ui, svc, theme, hero);
        ui.add_space(28.0);

        let col_w = ui.available_width();
        ui.vertical(|ui| {
            ui.set_width(col_w);
            let col_top = ui.cursor().top();

            // The wide hero's larger type sits a little further from its head line.
            heading::names(ui, theme, &hero.names(WIDE_NAMES_GAP));
            meta(ui, col_top);
        });
    });
}

fn paint_hero_poster(ui: &mut Ui, svc: &Services, theme: &Theme, hero: &Hero<'_>) {
    let marks = svc.tile_marks(hero.kind, hero.id);
    poster::marked_image(ui, theme, hero.sizes.poster, marks, || {
        svc.images.poster_path(hero.poster_path, svc.settings.tmdb.poster_size)
    });
}

fn watch_button(ui: &mut Ui, theme: &Theme) -> egui::Response {
    widgets::button::add_named(
        ui,
        theme,
        (
            Atom::grow(),
            ICON_PLAY_CIRCLE.rich_text().size(theme.text_cta_icon).color(theme.btn_primary_fg),
            RichText::new(t!("media.watch").as_ref())
                .font(theme.emphasis_font(theme.text_subtitle))
                .color(theme.btn_primary_fg),
            Atom::grow(),
        ),
        widgets::button::Opts::primary(WATCH_BTN_SIZE),
        Some(t!("media.watch").as_ref()),
    )
}

fn trailers_button(ui: &mut Ui, theme: &Theme) -> egui::Response {
    let label = t!("media.trailers");
    let button = ExpandingIcon {
        id_salt: "media-trailers",
        icon: ICON_LOCAL_MOVIES,
        label: label.as_ref(),
        height: WATCH_BTN_SIZE.y,
        tint: theme.title,
        selected: false,
    };

    widgets::button::expanding_icon(ui, theme, &button)
}

fn lists_button(ui: &mut Ui, theme: &Theme, mark: LibraryMark) -> egui::Response {
    let label = lists_label(mark);
    let button = ExpandingIcon {
        id_salt: "media-lists",
        icon: lists::button_icon(mark),
        label: label.as_ref(),
        height: WATCH_BTN_SIZE.y,
        tint: lists_tint(theme, mark),
        selected: !mark.is_empty(),
    };

    widgets::button::expanding_icon(ui, theme, &button)
}

fn lists_label(mark: LibraryMark) -> Cow<'static, str> {
    match mark.status {
        Some(status) => crate::i18n::list_status_label(status),
        None if mark.liked => t!("library.liked"),
        None => t!("library.add"),
    }
}

fn lists_tint(theme: &Theme, mark: LibraryMark) -> Color32 {
    if mark.status.is_none() && mark.liked { theme.liked } else { theme.title }
}

fn facts(ui: &mut Ui, details: &MediaDetails, theme: &Theme) {
    ui.horizontal_wrapped(|ui| {
        for (label, value) in fact_list(details) {
            fact(ui, label.as_ref(), &value, theme);
        }
    });
}

/// Release, budget and countries, those the title has.
fn fact_list(details: &MediaDetails) -> Vec<(Cow<'static, str>, String)> {
    let mut facts = Vec::new();
    let release = details
        .released
        .as_deref()
        .map(crate::i18n::format_release_date)
        .or_else(|| details.year.map(|year| year.to_string()));

    if let Some(release) = release {
        facts.push((t!("media.release"), release));
    }

    if let Some(budget) = details.budget {
        facts.push((t!("media.budget"), format_money(budget)));
    }

    if !details.countries.is_empty() {
        facts.push((t!("media.countries"), details.countries.join(", ")));
    }

    facts
}

fn fact(ui: &mut Ui, label: &str, value: &str, theme: &Theme) {
    ui.vertical(|ui| {
        fact_lines(ui, label, value, theme);
    });

    ui.add_space(24.0);
}

fn fact_lines(ui: &mut Ui, label: &str, value: &str, theme: &Theme) {
    ui.label(text::note(theme, label));
    ui.label(text::plain(value, theme.text_section, theme.title));
}

/// Two facts to a row, each wrapping in its half.
fn facts_grid(ui: &mut Ui, details: &MediaDetails, theme: &Theme) {
    let facts = fact_list(details);
    for pair in facts.chunks(2) {
        ui.columns(2, |columns| {
            for (column, (label, value)) in columns.iter_mut().zip(pair) {
                fact_lines(column, label.as_ref(), value, theme);
            }
        });

        ui.add_space(NARROW_BUTTON_GAP);
    }
}

/// Sizes of the cards in a row of people or titles.
#[derive(Clone, Copy)]
struct CardSize {
    /// Width of the picture and of the captions under it.
    tile_w: f32,
    photo: Vec2,
    caption_gap: f32,
    line_gap: f32,
    name_size: f32,
    role_size: f32,
    /// Rows the caption under the name may take.
    role_rows: u8,
}

impl CardSize {
    /// A person card at the row's [`poster::card_scale`].
    fn scaled(theme: &Theme, scale: f32) -> Self {
        Self {
            tile_w: PERSON_TILE_W * scale,
            photo: PERSON_PHOTO * scale,
            caption_gap: CARD_CAPTION_GAP * scale,
            line_gap: CARD_LINE_GAP * scale,
            name_size: theme.text_caption * scale,
            role_size: theme.text_micro * scale,
            role_rows: 2,
        }
    }

    /// A person card, [`NARROW_CARDS_SHOWN`] of them across `row_w`, with
    /// captions at their own size however small the picture gets.
    fn narrow(theme: &Theme, row_w: f32) -> Self {
        let pitch = row_w / NARROW_CARDS_SHOWN;
        let tile_w = pitch - CARD_GAP - theme.ring_pad() * 2.0;
        let photo = vec2(tile_w, tile_w * POSTER_ASPECT);

        Self { tile_w, photo, ..Self::scaled(theme, 1.0) }
    }

    /// The card with the room its focus ring takes around the picture.
    fn well(self, ui: &Ui, theme: &Theme) -> Vec2 {
        let pad = theme.ring_pad();
        let role_rows = f32::from(self.role_rows);
        let (name_slot, role_slot) = ui.ctx().fonts_mut(|f| {
            (
                f.row_height(&theme.ui_font(self.name_size)) * 2.0,
                f.row_height(&theme.ui_font(self.role_size)) * role_rows,
            )
        });

        let height = pad + self.photo.y + self.caption_gap + name_slot + self.line_gap + role_slot;
        vec2(self.tile_w + pad * 2.0, height)
    }
}

/// What a card shows.
struct CardFace<'a> {
    image: ImageSlot<'a>,
    name: &'a str,
    role: &'a str,
    /// Under the pointer or the D-pad.
    is_lit: bool,
}

/// A card in `rect`, as [`CardSize::well`] sized it. Returns the picture's rect.
fn paint_card(ui: &Ui, theme: &Theme, rect: Rect, size: &CardSize, face: &CardFace<'_>) -> Rect {
    let pad = theme.ring_pad();
    let name_wrap = Wrap { color: theme.title, font_size: size.name_size, width: size.tile_w, max_rows: 2 };
    let name = poster::wrap_lines(ui, theme, face.name, name_wrap);
    let role_rows = usize::from(size.role_rows);
    let role_wrap = Wrap { color: theme.muted, font_size: size.role_size, max_rows: role_rows, ..name_wrap };
    let role = poster::wrap_lines(ui, theme, face.role, role_wrap);

    let name_h = name.size().y;
    let photo_rect = Rect::from_min_size(rect.min + vec2(pad, pad), size.photo);

    poster::paint_poster(ui, photo_rect, face.image, theme);
    if face.is_lit {
        poster::hover_ring(ui, photo_rect, theme);
    }

    let name_pos = pos2(photo_rect.left(), photo_rect.bottom() + size.caption_gap);
    ui.painter().galley(name_pos, name, theme.title);
    ui.painter().galley(name_pos + vec2(0.0, name_h + size.line_gap), role, theme.muted);

    photo_rect
}

fn people(ui: &mut Ui, row: &CardRow<'_, CreditPerson>, svc: &Services, theme: &Theme) -> Option<NavAction> {
    let heading_top = ui.cursor().top();
    heading::section(ui, theme, row.title);

    let size = CardSize::scaled(theme, poster::card_scale(ui.available_width()));
    person_cards(ui, row, svc, theme, PersonRow { size, heading_top })
}

#[derive(Clone, Copy)]
struct PersonRow {
    size: CardSize,
    heading_top: f32,
}

fn person_cards(
    ui: &mut Ui,
    row: &CardRow<'_, CreditPerson>,
    svc: &Services,
    theme: &Theme,
    layout: PersonRow,
) -> Option<NavAction> {
    let PersonRow { size, heading_top } = layout;
    let well = size.well(ui, theme);
    let mut action = None;

    scroll::headed(ui, row.salt, heading_top, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = CARD_GAP;
            for person in row.items {
                let (rect, response) = ui.allocate_exact_size(well, Sense::click());
                let response = widgets::button::pointing(response);
                if response.clicked() {
                    action = Some(NavAction::OpenPerson { person: person.clone() });
                }

                if !poster::in_load_window(ui, rect) {
                    continue;
                }

                let url = tmdb_image_url(person.profile_path.as_deref(), "w185");
                let image = svc.images.slot(url.as_deref());
                let is_lit = focus::own_mark(&response);
                let face = CardFace { image, name: &person.name, role: &person.role, is_lit };
                paint_card(ui, theme, rect, &size, &face);
            }
        });
    });

    action
}

fn shelf(ui: &mut Ui, row: &CardRow<'_, CatalogItem>, svc: &Services, theme: &Theme) -> Option<NavAction> {
    if row.items.is_empty() {
        return None;
    }

    let heading_top = ui.cursor().top();
    heading::section(ui, theme, row.title);

    // On a phone the tiles shrink to show that the row scrolls.
    let ShelfFit { scale, gap } = poster::shelf_fit(ui.ctx(), theme, ui.available_width());
    let mut action = None;

    scroll::headed(ui, row.salt, heading_top, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;

            for item in row.items {
                let look = TileLook { marks: svc.tile_marks(item.kind, item.id), scale };
                if let Some(nav) = poster::catalog_tile(ui, theme, item, svc.posters(), look) {
                    action = Some(nav);
                }
            }
        });
    });

    action
}

fn scroll_page(ui: &mut Ui, kind: MediaKind, id: TmdbId, is_scroll_reset: bool, add: impl FnOnce(&mut Ui)) {
    scroll::page(ui, ("media-page", kind, id), is_scroll_reset, add);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Navigation;
    use crate::services::jobs::OpenTarget;

    fn sample_item() -> CatalogItem {
        CatalogItem {
            id: TmdbId::new(1),
            kind: MediaKind::Movie,
            title: "Dune".into(),
            year: Some(2021),
            vote: Some(8.0),
            poster_path: Some("/dune.jpg".into()),
        }
    }

    fn just_cached(imdb_id: Option<String>) -> CacheHit<Box<MediaDetails>> {
        let film = OpenTarget { kind: MediaKind::Movie, id: TmdbId::new(603), runtime_minutes: None };
        let details = MediaDetails { imdb_id, ..jobs::test_details(film) };

        CacheHit { value: Box::new(details), fetched_at: i64::MAX }
    }

    fn screen_with_source_popup() -> MediaScreen {
        let mut screen = MediaScreen::default();
        screen.seed(sample_item());
        screen.sources = SourcePopup::test_open();

        screen
    }

    #[test]
    fn seed_starts_intro_once() {
        let mut screen = MediaScreen::default();

        screen.seed(sample_item());
        screen.start_intro_if_pending(1.0);
        assert!(intro::running(screen.intro_at, 1.05));

        screen.start_intro_if_pending(1.1);
        assert!((intro::t(screen.intro_at, 1.1) - intro::t(Some(1.0), 1.1)).abs() < f32::EPSILON);
    }

    #[test]
    fn returning_without_seed_does_not_replay() {
        let mut screen = MediaScreen::default();

        screen.seed(sample_item());
        screen.start_intro_if_pending(0.0);
        assert!(!intro::running(screen.intro_at, 1.0));

        screen.start_intro_if_pending(10.0);
        assert!(!intro::running(screen.intro_at, 10.0));
    }

    #[test]
    fn seed_asks_to_reset_scroll() {
        let mut screen = MediaScreen::default();
        assert!(!screen.is_scroll_reset);

        screen.seed(sample_item());
        assert!(screen.is_scroll_reset);
    }

    #[test]
    fn a_card_without_an_imdb_id_is_loaded_again_for_the_sources() {
        let card = just_cached(None);

        let is_kept = is_current(&card, true);

        assert!(!is_kept);
    }

    #[test]
    fn a_card_without_an_imdb_id_is_kept_when_there_are_no_sources() {
        let card = just_cached(None);

        let is_kept = is_current(&card, false);

        assert!(is_kept);
    }

    #[test]
    fn a_card_with_an_imdb_id_is_kept_for_the_sources() {
        let card = just_cached(Some(String::from("tt0133093")));

        let is_kept = is_current(&card, true);

        assert!(is_kept);
    }

    #[test]
    fn back_closes_the_source_popup() {
        let mut screen = screen_with_source_popup();

        let is_handled = screen.on_back();

        assert!(is_handled);
        assert!(!screen.sources.is_open());
    }

    #[test]
    fn back_closes_the_source_popup_before_the_lists() {
        let mut screen = screen_with_source_popup();
        screen.lists_anchor = Some(Rect::ZERO);

        let is_handled = screen.on_back();

        assert!(is_handled);
        assert!(!screen.sources.is_open());
        assert_eq!(screen.lists_anchor, Some(Rect::ZERO));
    }

    #[test]
    fn seeding_another_title_closes_the_source_popup() {
        let mut screen = screen_with_source_popup();

        screen.seed(CatalogItem { id: TmdbId::new(2), ..sample_item() });

        assert!(!screen.sources.is_open());
    }

    #[test]
    fn a_picked_source_leaves_the_focus_on_watch() {
        let ctx = Context::default();
        platform::set_navigation(&ctx, Navigation::Directional);
        let watch = Id::new("watch");

        let action = picked_action(&ctx, SourcePick::Torrents, Some(watch));

        assert_eq!(action, NavAction::WatchTorrents);
        assert_eq!(ctx.memory(egui::Memory::focused), Some(watch));
    }
}
