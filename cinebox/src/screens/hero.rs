//! The head of a title's page: its picture with the names beside it and the buttons under them.

use std::borrow::Cow;

use cinebox_core::LibraryMark;
use cinebox_plugins::CardShape;
use egui::{Atom, Color32, Direction, Layout, Rect, Response, RichText, Ui, Vec2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::ICON_PLAY_CIRCLE;
use rust_i18n::t;

use super::title_pane;
use crate::platform::{self, Compact};
use crate::screens::play::WatchCard;
use crate::services::Services;
use crate::theme::Theme;
use crate::title::{PosterRef, TitleRef};
use crate::widgets::button::{self, ExpandingIcon, Opts};
use crate::widgets::lists::{self, MenuPick};
use crate::widgets::poster::{self, OwnPicture};
use crate::widgets::{flyout, heading, intro, scroll};

pub(crate) const WATCH_BTN_SIZE: Vec2 = vec2(176.0, 46.0);

/// Year/country header and the "Details" heading share this size; both are
/// local to the hero so `theme.text_section` stays untouched for every other
/// screen (home shelf titles, person credits, settings, torrents, trailers).
pub(crate) const HERO_LABEL_SIZE: f32 = 19.0;
/// Tagline size; local so `theme.text_subtitle` keeps its size everywhere
/// else (player overlay, trailers modal, rating pill, Watch/Trailer buttons).
pub(crate) const HERO_TAGLINE_SIZE: f32 = 22.0;
/// Minimum breathing room above and below the rating/bits group when it is
/// centered between the tagline and the Watch/Trailers buttons.
pub(crate) const MIN_META_GAP: f32 = 12.0;
/// Above the wide hero.
pub(crate) const HERO_TOP: f32 = 12.0;

/// The hero poster of an upright phone, beside a column of text about as wide.
const NARROW_POSTER: Vec2 = vec2(120.0, 180.0);
/// Between the hero's poster and its text column, and between stacked blocks.
pub(crate) const NARROW_GAP: f32 = 16.0;
/// Between the buttons under the hero on an upright phone.
pub(crate) const NARROW_BUTTON_GAP: f32 = 12.0;
/// Between the wide hero's picture and its text column.
const HERO_GAP: f32 = 28.0;
/// Between the wide hero's head line and its title.
const WIDE_NAMES_GAP: f32 = 6.0;
/// Between the buttons of the wide hero.
const HERO_BUTTON_GAP: f32 = 12.0;
/// Above and below the hero of a phone on its side, inside the page.
const SHORT_HERO_ROOM: f32 = 24.0;
/// A phone on its side never shrinks the poster below this, however short the screen.
const SHORT_POSTER_MIN_H: f32 = 180.0;
/// Poster height to width.
pub(crate) const POSTER_ASPECT: f32 = 1.5;

/// How the page of a title opens.
#[derive(Debug, Default)]
pub(crate) struct Intro {
    /// When the hero began to grow.
    pub started_at: Option<f64>,

    from: IntroFrom,

    /// The hero begins to grow on the next frame.
    is_pending: bool,

    /// The page starts from its top. Whoever shows it takes this back.
    pub is_scroll_reset: bool,
}

/// What the hero grows from as the page opens.
#[derive(Debug, Clone, Copy, Default)]
enum IntroFrom {
    /// The tile that was opened.
    #[default]
    Tile,
    /// The smaller hero of the torrents or of a source's releases, on Back from them.
    Releases,
}

/// The screen the page lays out for.
#[derive(Debug, Clone, Copy)]
struct PageSize {
    compact: Option<Compact>,
    /// Height of the page on screen.
    height: f32,
    /// Of the title's pane on the page of its releases, from which the hero grows back.
    releases_pane_w: f32,
}

/// Poster and text sizes of the hero at a point of its intro.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeroSizes {
    /// The place of a poster; a picture of another shape is as large as a tile of it beside a poster.
    pub poster: Vec2,
    pub title: f32,
    pub head: f32,
}

/// Where the page stands this frame: how far the hero has grown, and whether
/// it jumps back to the top.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PageLayout {
    pub sizes: HeroSizes,
    pub is_scroll_reset: bool,
    pub compact: Option<Compact>,
}

#[derive(Debug)]
pub(crate) struct Hero<'a> {
    pub id: TitleRef<'a>,
    pub poster: Option<PosterRef<'a>>,
    pub shape: CardShape,
    pub title: &'a str,
    /// The line above the title.
    pub head: &'a str,
    pub sizes: HeroSizes,
}

/// What a button with an icon and a label shows.
pub(crate) struct ButtonFace<'a> {
    pub icon: MaterialIcon,
    pub label: &'a str,
    pub tint: Color32,
    pub is_selected: bool,
}

/// The menu of the lists button, which hangs under it while it is open.
pub(crate) struct ListsMenu<'a> {
    /// `Some` while the menu is open; follows the button as the page scrolls.
    pub anchor: &'a mut Option<Rect>,

    /// Where the button is this frame. The menu closes without it.
    pub button: Option<Rect>,

    pub is_toggled: bool,
}

impl Intro {
    /// For a title that was opened from its tile.
    #[must_use]
    pub(crate) fn from_tile() -> Self {
        Self { is_pending: true, is_scroll_reset: true, ..Self::default() }
    }

    /// The hero grows back from that of the torrents or of the releases, the reverse of their own intro.
    pub(crate) fn back_from_releases(&mut self) {
        self.from = IntroFrom::Releases;
        self.is_pending = true;
    }

    pub(crate) fn start_if_pending(&mut self, now: f64) {
        if self.is_pending {
            self.started_at = Some(now);
            self.is_pending = false;
        }
    }

    /// The page's sizes this frame, the hero's on their way in.
    pub(crate) fn layout(&mut self, ui: &Ui, theme: &Theme) -> PageLayout {
        let now = ui.input(|input| input.time);
        self.start_if_pending(now);

        if intro::running(self.started_at, now) {
            ui.ctx().request_repaint();
        }

        let compact = platform::compact(ui.ctx());
        let releases_pane_w = title_pane::pane_width(ui.ctx(), theme, ui.available_width());
        let page = PageSize { compact, height: ui.available_height(), releases_pane_w };
        let sizes = HeroSizes::at(theme, self.from, page, intro::t(self.started_at, now));

        PageLayout { sizes, is_scroll_reset: self.is_scroll_reset, compact }
    }
}

impl HeroSizes {
    #[must_use]
    fn at(theme: &Theme, from: IntroFrom, page: PageSize, t: f32) -> Self {
        let start = Self::start(theme, from, page);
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

    fn start(theme: &Theme, from: IntroFrom, page: PageSize) -> Self {
        match from {
            IntroFrom::Tile => {
                Self { poster: vec2(theme.tile_w, theme.tile_h), title: theme.text_small, head: theme.text_caption }
            }
            IntroFrom::Releases => {
                let poster = title_pane::poster_at_rest(theme, page.compact, page.releases_pane_w);
                let head = title_pane::head_sizes(theme, page.compact);

                Self { poster, title: head.title, head: head.head }
            }
        }
    }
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

impl Hero<'_> {
    /// How large the picture is.
    #[must_use]
    pub(crate) fn picture_size(&self) -> Vec2 {
        poster::size_in_shape(self.sizes.poster, self.shape)
    }

    fn names(&self, gap: f32) -> heading::Names<'_> {
        let HeroSizes { head: head_size, title: title_size, .. } = self.sizes;

        heading::Names { head: self.head, title: self.title, head_size, title_size, gap }
    }

    fn paint_picture(&self, ui: &mut Ui, svc: &Services, theme: &Theme, size: Vec2) {
        let marks = svc.tile_marks(self.id);
        let picture = OwnPicture { title: self.id, poster: self.poster, shape: self.shape, size, marks };

        poster::marked_image(ui, theme, svc.posters(), picture);
    }

    /// The picture with the names beside it, and under them what `meta` adds; it gets the top of their column.
    pub(crate) fn show<R>(
        &self,
        ui: &mut Ui,
        svc: &Services,
        theme: &Theme,
        meta: impl FnOnce(&mut Ui, f32) -> R,
    ) -> R {
        ui.horizontal(|ui| {
            self.paint_picture(ui, svc, theme, self.picture_size());
            ui.add_space(HERO_GAP);

            let col_w = ui.available_width();
            let column = ui.vertical(|ui| {
                ui.set_width(col_w);
                let col_top = ui.cursor().top();

                // The wide hero's larger type sits a little further from its head line.
                heading::names(ui, theme, &self.names(WIDE_NAMES_GAP));

                meta(ui, col_top)
            });

            column.inner
        })
        .inner
    }

    /// The picture with the head line and the title beside it, and under them
    /// what `meta` adds.
    pub(crate) fn show_narrow(&self, ui: &mut Ui, svc: &Services, theme: &Theme, meta: impl FnOnce(&mut Ui)) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = NARROW_GAP;
            self.paint_picture(ui, svc, theme, self.picture_size());

            let col_w = ui.available_width();
            ui.vertical(|ui| {
                ui.set_width(col_w);
                heading::names(ui, theme, &self.names(heading::NAMES_GAP));
                meta(ui);
            });
        });
    }

    /// The picture across the page and the names under it, for one too wide to have them beside it.
    pub(crate) fn show_stacked(&self, ui: &mut Ui, svc: &Services, theme: &Theme) {
        let size = self.picture_size();
        let width = ui.available_width();

        self.paint_picture(ui, svc, theme, size * (width / size.x));
        ui.add_space(NARROW_GAP);
        heading::names(ui, theme, &self.names(heading::NAMES_GAP));
    }
}

impl ListsMenu<'_> {
    /// Applies what the user picks to `card`, which is asked for only while the menu is open.
    pub(crate) fn show(self, ui: &Ui, svc: &mut Services, theme: &Theme, card: impl FnOnce() -> Option<WatchCard>) {
        let Self { anchor: open_at, button, is_toggled } = self;

        if is_toggled {
            *open_at = match open_at {
                Some(_) => None,
                None => button,
            };
        }

        let Some(anchor) = open_at.and(button) else {
            *open_at = None;
            return;
        };
        *open_at = Some(anchor);

        let Some(card) = card() else {
            return;
        };

        let mark = svc.library_mark(card.id());
        let mut pick = None;
        let placement = flyout::Placement { id: "cinebox-media-lists", anchor, width: lists::menu_width() };
        let out = flyout::show_below(ui.ctx(), theme, placement, |ui, theme| pick = lists::menu(ui, theme, mark));

        match pick {
            Some(MenuPick::Status(status)) => {
                svc.set_list_status(&card, status);
                *open_at = None;
            }
            Some(MenuPick::Liked(liked)) => svc.set_liked(&card, liked),
            Some(MenuPick::Clear) => {
                svc.set_list_status(&card, None);
                svc.set_liked(&card, false);
                *open_at = None;
            }
            None if out.dismissed => *open_at = None,
            None => {}
        }
    }
}

/// The scrolled page of `title` under its hero.
pub(crate) fn scroll_page(ui: &mut Ui, title: TitleRef<'_>, is_scroll_reset: bool, add: impl FnOnce(&mut Ui)) {
    match title {
        TitleRef::Tmdb { kind, id } => scroll::page(ui, ("media-page", kind, id), is_scroll_reset, add),
        TitleRef::Plugin { plugin, item } => scroll::page(ui, ("card-page", plugin, item), is_scroll_reset, add),
    }
}

/// Room so that the buttons end with the hero's picture at `column_bottom`.
pub(crate) fn room_above_buttons(ui: &mut Ui, column_bottom: f32) {
    let gap = (column_bottom - ui.cursor().top() - WATCH_BTN_SIZE.y).max(MIN_META_GAP);
    ui.add_space(gap);
}

/// The buttons of the wide hero, side by side.
pub(crate) fn button_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = HERO_BUTTON_GAP;

        add(ui)
    });

    row.inner
}

/// A button that fills `size`, as on an upright phone.
pub(crate) fn stretched(ui: &mut Ui, size: Vec2, add: impl FnOnce(&mut Ui) -> Response) -> Response {
    let justified = Layout::centered_and_justified(Direction::LeftToRight);

    ui.allocate_ui_with_layout(size, justified, add).inner
}

pub(crate) fn watch_button(ui: &mut Ui, theme: &Theme) -> Response {
    button::add_named(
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
        Opts::primary(WATCH_BTN_SIZE),
        Some(t!("media.watch").as_ref()),
    )
}

/// On touch there is no hover to unfold an [`ExpandingIcon`], so the label shows from the start.
pub(crate) fn labeled_button(ui: &mut Ui, theme: &Theme, face: &ButtonFace<'_>) -> Response {
    let glyph = face.icon.rich_text().size(theme.text_cta_icon).color(face.tint);
    let opts = Opts::secondary(vec2(0.0, WATCH_BTN_SIZE.y)).selected(face.is_selected);

    button::glyph_label(ui, theme, glyph, face.label, opts)
}

pub(crate) fn lists_button(ui: &mut Ui, theme: &Theme, mark: LibraryMark) -> Response {
    let label = lists_label(mark);
    let button = ExpandingIcon {
        id_salt: "media-lists",
        icon: lists::button_icon(mark),
        label: label.as_ref(),
        height: WATCH_BTN_SIZE.y,
        tint: lists_tint(theme, mark),
        selected: !mark.is_empty(),
    };

    button::expanding_icon(ui, theme, &button)
}

/// [`lists_button`] with its label shown, on an upright phone.
pub(crate) fn labeled_lists_button(ui: &mut Ui, theme: &Theme, size: Vec2, mark: LibraryMark) -> Response {
    let label = lists_label(mark);
    let face = ButtonFace {
        icon: lists::button_icon(mark),
        label: label.as_ref(),
        tint: lists_tint(theme, mark),
        is_selected: !mark.is_empty(),
    };

    stretched(ui, size, |ui| labeled_button(ui, theme, &face))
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
