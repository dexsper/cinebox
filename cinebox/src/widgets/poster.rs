//! Tiles of titles and of plugin cards: a picture with its marks, a title and a line under it.

use std::cell::Cell;
use std::sync::Arc;

use cinebox_core::{LibraryMark, PosterSize};
use cinebox_plugins::CardShape;
use egui::{Align2, FontId, Image, Rect, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType, pos2, text::LayoutJob, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::{ICON_BROKEN_IMAGE, ICON_FAVORITE, ICON_HIDE_IMAGE, ICON_PLAY_ARROW};

use crate::platform::{self, Compact};
use crate::services::images::{ImageCache, ImageSlot};
use crate::theme::Theme;
use crate::title::{PosterRef, TitleRef};
use crate::widgets::button::pointing;
use crate::widgets::focus;

const CAPTION_GAP: f32 = 4.0;
const LINE_GAP: f32 = 2.0;
const TITLE_ROWS: f32 = 2.0;

/// Width to height of a wide picture.
const WIDE_ASPECT: f32 = 16.0 / 9.0;
/// How many posters side by side are as wide as a wide picture. A TV shows four wide pictures in a row, as Android TV
/// lays them out.
const POSTERS_IN_WIDE: f32 = 1.6;

/// Extra clip margin so a shelf that is about to enter view starts decoding.
pub(crate) const LOAD_MARGIN: f32 = 280.0;

/// The whole of a texture, in its own coordinates.
const WHOLE: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(1.0, 1.0) };

/// Cache key for [`caption_h`]: every input that changes the measured
/// caption height, as bit patterns so the key can derive `Eq`.
#[derive(Clone, Copy, PartialEq, Eq)]
struct CaptionKey {
    text_small: u32,
    text_caption: u32,
    pixels_per_point: u32,
    scale: u32,
}

thread_local! {
    /// Caption height for the key above, so a grid of tiles does not lock
    /// the font atlas twice per tile per frame.
    static CAPTION_H: Cell<Option<(CaptionKey, f32)>> = const { Cell::new(None) };
}

fn caption_h(ui: &Ui, theme: &Theme, scale: f32) -> f32 {
    let key = CaptionKey {
        text_small: theme.text_small.to_bits(),
        text_caption: theme.text_caption.to_bits(),
        pixels_per_point: ui.ctx().pixels_per_point().to_bits(),
        scale: scale.to_bits(),
    };

    let cached = CAPTION_H.get().filter(|(cached_key, _)| *cached_key == key);
    if let Some((_, height)) = cached {
        return height;
    }

    let (title_rows_h, year_h) = ui.ctx().fonts_mut(|f| {
        (
            f.row_height(&theme.ui_font(theme.text_small * scale)) * TITLE_ROWS,
            f.row_height(&theme.ui_font(theme.text_caption * scale)),
        )
    });

    let height = CAPTION_GAP * scale + title_rows_h + LINE_GAP * scale + year_h;
    CAPTION_H.set(Some((key, height)));

    height
}

pub(crate) fn in_load_window(ui: &Ui, rect: Rect) -> bool {
    ui.is_rect_visible(rect.expand(LOAD_MARGIN))
}

/// Pass to [`watched_badge`] (and the `scale` param of tile-sizing helpers)
/// for posters that are not catalog tiles, e.g. the hero poster on the media
/// detail page or the torrents explorer's left-pane poster — those keep
/// their existing fixed size and are not part of the responsive grid/shelf
/// scaling driven by [`card_scale`].
pub(crate) const UNSCALED: f32 = 1.0;
/// On a title's own picture narrower than this, the marks shrink with it, or they would cover each other.
const MARKS_W: f32 = 94.0;

/// Multiplier for card sizes, driven by the width available to the current
/// row/grid. Today's tile size is the floor: cards never shrink below it,
/// and grow up to `MAX_SCALE` as the window widens. Aspect ratio is kept
/// because callers scale width and height by the same factor.
///
/// Callers must sample `ui.available_width()` from the row/grid's *outer*
/// `Ui`, before entering a `horizontal_wrapped` or `scroll::horizontal` —
/// a horizontal `ScrollArea`'s inner `Ui` reports an effectively unbounded
/// width, not the visible viewport width.
pub(crate) fn card_scale(available_w: f32) -> f32 {
    const FLOOR_W: f32 = 750.0;
    const CEIL_W: f32 = 1900.0;
    const MAX_SCALE: f32 = 1.45;

    if available_w <= FLOOR_W {
        return 1.0;
    }

    let t = ((available_w - FLOOR_W) / (CEIL_W - FLOOR_W)).min(1.0);
    1.0 + t * (MAX_SCALE - 1.0)
}

/// How a shelf sizes and spaces its tiles.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ShelfFit {
    pub scale: f32,
    /// Between neighboring tiles.
    pub gap: f32,
}

/// How a grid of tiles fills its width exactly.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GridFit {
    pub columns: u16,
    pub scale: f32,
    /// Between neighboring tiles.
    pub gap: f32,
    /// Between rows of tiles.
    pub row_gap: f32,
}

/// Tiles across an upright phone's shelf: the cut-off last one shows that the row scrolls.
const NARROW_SHELF_TILES: f32 = 3.3;
const NARROW_WIDE_SHELF_TILES: f32 = 1.65;
const NARROW_GRID_COLUMNS: u16 = 3;
const NARROW_WIDE_COLUMNS: u16 = 2;
/// Poster height on a phone held sideways: a shelf's title and row fit its
/// short screen with the next title in view.
const SHORT_TILE_H: f32 = 150.0;
/// A phone's tiles shrink to this share of today's size at most.
const COMPACT_MIN_SCALE: f32 = 0.5;
const COMPACT_MAX_COLUMNS: u16 = 12;
/// Tiles on a phone touch: the ring's padding inside each tile already parts them.
const COMPACT_GAP: f32 = 0.0;
const COMPACT_ROW_GAP: f32 = 4.0;
const SHELF_GAP: f32 = 12.0;

/// How large a picture of `shape` is where a poster would be as large as `poster`.
#[must_use]
pub(crate) fn size_in_shape(poster: Vec2, shape: CardShape) -> Vec2 {
    match shape {
        CardShape::Poster => poster,
        CardShape::Square => Vec2::splat(poster.x),
        CardShape::Wide => {
            let width = poster.x * POSTERS_IN_WIDE;

            vec2(width, width / WIDE_ASPECT)
        }
    }
}

/// How large the picture of a tile is at scale 1.
#[must_use]
pub(crate) fn picture_size(theme: &Theme, shape: CardShape) -> Vec2 {
    size_in_shape(vec2(theme.tile_w, theme.tile_h), shape)
}

/// Scale and spacing of a shelf `available_w` wide, sampled like
/// [`card_scale`]. On a phone tiles may shrink below today's size.
#[must_use]
pub(crate) fn shelf_fit(ctx: &egui::Context, theme: &Theme, shape: CardShape, available_w: f32) -> ShelfFit {
    match platform::compact(ctx) {
        None => ShelfFit { scale: card_scale(available_w), gap: SHELF_GAP },
        Some(Compact::Narrow) => {
            let tiles = match shape {
                CardShape::Poster | CardShape::Square => NARROW_SHELF_TILES,
                CardShape::Wide => NARROW_WIDE_SHELF_TILES,
            };

            let gaps = COMPACT_GAP * tiles.floor();
            let well_w = (available_w - gaps) / tiles;
            ShelfFit { scale: scale_for_well(theme, shape, well_w), gap: COMPACT_GAP }
        }
        Some(Compact::Short) => ShelfFit { scale: short_scale(theme), gap: COMPACT_GAP },
    }
}

/// Columns and scale of a phone's grid `available_w` wide: a few upright,
/// as many as fit sideways, each tile stretched so the row ends flush. `None`
/// elsewhere, where tiles wrap at their [`card_scale`].
#[must_use]
pub(crate) fn grid_fit(ctx: &egui::Context, theme: &Theme, shape: CardShape, available_w: f32) -> Option<GridFit> {
    let columns = match (platform::compact(ctx)?, shape) {
        (Compact::Narrow, CardShape::Poster | CardShape::Square) => NARROW_GRID_COLUMNS,
        (Compact::Narrow, CardShape::Wide) => NARROW_WIDE_COLUMNS,
        (Compact::Short, _) => short_columns(theme, shape, available_w),
    };

    let gaps = COMPACT_GAP * f32::from(columns - 1);
    let well_w = (available_w - gaps) / f32::from(columns);
    let scale = scale_for_well(theme, shape, well_w);

    Some(GridFit { columns, scale, gap: COMPACT_GAP, row_gap: COMPACT_ROW_GAP })
}

fn short_scale(theme: &Theme) -> f32 {
    SHORT_TILE_H / theme.tile_h
}

/// As many Short-sized tiles as fit, so stretching only ever grows them.
fn short_columns(theme: &Theme, shape: CardShape, available_w: f32) -> u16 {
    let well_w = picture_size(theme, shape).x * short_scale(theme) + theme.ring_pad() * 2.0;
    let fits = |columns: &u16| f32::from(*columns) * well_w + COMPACT_GAP * f32::from(columns - 1) <= available_w;

    (2..=COMPACT_MAX_COLUMNS).take_while(fits).last().unwrap_or(1)
}

/// The scale at which a tile, ring padding included, is `well_w` wide.
fn scale_for_well(theme: &Theme, shape: CardShape, well_w: f32) -> f32 {
    let picture_w = well_w - theme.ring_pad() * 2.0;
    (picture_w / picture_size(theme, shape).x).max(COMPACT_MIN_SCALE)
}

/// Text and badges on a phone keep today's size while the tile shrinks, so
/// they stay readable; elsewhere they follow the tile.
fn detail_scale(ctx: &egui::Context, scale: f32) -> f32 {
    if platform::compact(ctx).is_none() {
        return scale;
    }

    scale.max(1.0)
}

/// What a tile shows. All of it is borrowed, so one is made on every frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tile<'a> {
    pub title: &'a str,

    pub caption: Caption<'a>,

    pub vote: Option<f32>,

    pub poster: Option<PosterRef<'a>>,

    /// How the poster fills a tile in the shape of a poster. In every other shape it is cropped.
    pub fit: Fit,

    /// More is about to be known of it, so that a poster it does not have is not missing yet.
    pub is_awaited: bool,
}

/// The line under the title of a tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Caption<'a> {
    /// A dash when the year is unknown.
    Year(Option<u16>),

    /// Whatever a plugin says of its card, cut to the width of the tile.
    Note(Option<&'a str>),
}

/// Local state painted over a tile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TileMarks {
    /// Playback was started at least once.
    pub watched: bool,

    pub library: LibraryMark,
}

/// Where tile posters come from and at what size.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Posters<'a> {
    pub images: &'a ImageCache,

    pub size: PosterSize,
}

/// What all tiles of a shelf or a grid have in common.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TileLook<'a> {
    pub posters: Posters<'a>,

    pub shape: CardShape,

    /// The row's [`card_scale`].
    pub scale: f32,
}

/// A title's own picture, large and with its marks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OwnPicture<'a> {
    pub title: TitleRef<'a>,

    pub poster: Option<PosterRef<'a>>,

    pub shape: CardShape,

    /// The place it fills.
    pub size: Vec2,

    pub marks: TileMarks,
}

/// How a picture fills a place of other proportions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fit {
    /// For a picture that has the proportions of the place, but for rounding.
    Stretch,

    /// What sticks out is cut off evenly on both sides.
    Crop,
}

impl Fit {
    /// For the poster of `title` in the place of a poster. TMDB has all of them in one shape, while a plugin may give any
    /// picture for its card, also one that is kept at TMDB.
    #[must_use]
    pub(crate) const fn of(title: TitleRef<'_>) -> Self {
        match title {
            TitleRef::Tmdb { .. } => Self::Stretch,
            TitleRef::Plugin { .. } => Self::Crop,
        }
    }

    /// The same picture in a place of `shape`. None is known to be wide or square.
    const fn in_shape(self, shape: CardShape) -> Self {
        match shape {
            CardShape::Poster => self,
            CardShape::Wide | CardShape::Square => Self::Crop,
        }
    }
}

/// How [`wrap_lines`] sets its text.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wrap {
    pub color: egui::Color32,
    pub font_size: f32,
    pub width: f32,
    pub max_rows: usize,
}

/// A round icon badge on a poster.
#[derive(Clone, Copy)]
struct Badge {
    center: egui::Pos2,
    radius: f32,
    icon: MaterialIcon,
    color: egui::Color32,
}

impl<'a> Posters<'a> {
    pub(crate) fn slot(self, poster: Option<PosterRef<'_>>) -> ImageSlot<'a> {
        let Some(poster) = poster else { return ImageSlot::Missing };

        self.images.poster(poster, self.size)
    }
}

/// How large a tile is with its captions and the room its focus ring takes.
#[must_use]
pub(crate) fn tile_size(ui: &Ui, theme: &Theme, look: TileLook<'_>) -> Vec2 {
    let TileLook { shape, scale, .. } = look;
    let detail = detail_scale(ui.ctx(), scale);
    let pad = theme.ring_pad();
    let picture = picture_size(theme, shape) * scale;

    vec2(picture.x + pad * 2.0, pad * 2.0 + picture.y + caption_h(ui, theme, detail))
}

/// `true` when the tile was pressed. `content` is asked only for a tile near the view; the others are nothing but their
/// size and their `name` for a screen reader.
pub(crate) fn tile<'a>(
    ui: &mut Ui,
    theme: &Theme,
    name: &str,
    look: TileLook<'_>,
    content: impl FnOnce() -> (Tile<'a>, TileMarks),
) -> bool {
    let size = tile_size(ui, theme, look);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = pointing(response);
    let announce = |label: &str| response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));

    if !in_load_window(ui, rect) {
        announce(name);
        return response.clicked();
    }

    let (tile, marks) = content();
    announce(if tile.title.is_empty() { name } else { tile.title });

    let TileLook { posters, shape, scale } = look;
    let detail = detail_scale(ui.ctx(), scale);
    let pad = theme.ring_pad();
    let picture = picture_size(theme, shape) * scale;
    let picture_rect = Rect::from_min_size(rect.min + vec2(pad, pad), picture);

    let poster = match tile.poster {
        None if tile.is_awaited => ImageSlot::Loading,
        poster => posters.slot(poster),
    };

    paint_picture(ui, picture_rect, poster, tile.fit.in_shape(shape), theme);
    paint_marks(ui, picture_rect, marks, theme, detail);

    if let Some(vote) = tile.vote.filter(|v| *v > 0.0) {
        vote_badge(ui, picture_rect, vote, theme, detail);
    }

    if focus::own_mark(&response) {
        hover_ring(ui, picture_rect, theme);
    }

    let title_pos = pos2(picture_rect.left(), picture_rect.bottom() + CAPTION_GAP * detail);

    let wrapped = wrap_title(ui, tile.title, theme, picture.x, detail);
    let title_height = wrapped.size().y;

    ui.painter().galley(title_pos, wrapped, theme.title);

    let caption_pos = title_pos + vec2(0.0, title_height + LINE_GAP * detail);
    let caption_size = theme.text_caption * detail;

    match tile.caption {
        Caption::Year(year) => {
            let year = year.map_or_else(|| String::from("—"), |year| year.to_string());
            ui.painter().text(caption_pos, Align2::LEFT_TOP, year, theme.ui_font(caption_size), theme.muted);
        }
        Caption::Note(Some(note)) => {
            let line = Wrap { color: theme.muted, font_size: caption_size, width: picture.x, max_rows: 1 };
            let note = wrap_lines(ui, theme, note, line);
            ui.painter().galley(caption_pos, note, theme.muted);
        }
        Caption::Note(None) => {}
    }

    response.clicked()
}

pub(crate) fn hover_ring(ui: &Ui, poster: Rect, theme: &Theme) {
    let pad = theme.ring_pad();
    let ring = poster.expand(pad);
    let radius = theme.radius_poster + pad;

    ui.painter().rect_stroke(
        ring,
        theme.rounding(radius),
        Stroke::new(theme.ring_w, theme.ring),
        egui::StrokeKind::Inside,
    );
}

fn wrap_title(ui: &Ui, title: &str, theme: &Theme, width: f32, scale: f32) -> Arc<egui::Galley> {
    let wrap = Wrap { color: theme.title, font_size: theme.text_small * scale, width, max_rows: 2 };

    wrap_lines(ui, theme, title, wrap)
}

/// Wrap `text` to `max_rows` at `width`, ellipsizing overflow.
///
/// The actual layout is memoized by egui's galley cache (keyed by the job),
/// so repeated frames only pay for building the `LayoutJob`.
pub(crate) fn wrap_lines(ui: &Ui, theme: &Theme, text: &str, wrap: Wrap) -> Arc<egui::Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), theme.ui_font(wrap.font_size), wrap.color, wrap.width);
    job.wrap.max_rows = wrap.max_rows;
    job.wrap.break_anywhere = false;
    job.wrap.overflow_character = Some('…');
    ui.painter().layout_job(job)
}

/// A poster of TMDB, or another picture that has the proportions of `rect`.
pub(crate) fn paint_poster(ui: &Ui, rect: Rect, poster: ImageSlot<'_>, theme: &Theme) {
    paint_picture(ui, rect, poster, Fit::Stretch, theme);
}

/// The part of a `picture` with the proportions of `place`, taken from its middle.
fn cropped(picture: Vec2, place: Vec2) -> Rect {
    let part = vec2(place.x * picture.y, place.y * picture.x);
    let larger_side = part.max_elem();
    if larger_side <= 0.0 {
        return WHOLE;
    }

    Rect::from_center_size(WHOLE.center(), part / larger_side)
}

fn paint_picture(ui: &Ui, rect: Rect, picture: ImageSlot<'_>, fit: Fit, theme: &Theme) {
    let rounding = theme.rounding(theme.radius_poster);
    ui.painter().rect_filled(rect, rounding, theme.poster_placeholder);

    match picture {
        ImageSlot::Ready(texture) => {
            let shown = match fit {
                Fit::Stretch => WHOLE,
                Fit::Crop => cropped(texture.size_vec2(), rect.size()),
            };
            let image = Image::new(texture).fit_to_exact_size(rect.size()).corner_radius(rounding);
            image.maintain_aspect_ratio(false).uv(shown).paint_at(ui, rect);
        }
        ImageSlot::Loading => paint_slot_icon(ui, rect, ICON_BROKEN_IMAGE, theme),
        ImageSlot::Missing => paint_slot_icon(ui, rect, ICON_HIDE_IMAGE, theme),
    }
}

fn paint_slot_icon(ui: &Ui, rect: Rect, icon: MaterialIcon, theme: &Theme) {
    let size = (rect.width().min(rect.height()) * 0.34).clamp(28.0, 52.0);
    let font = FontId::new(size, icon.font_family());
    let galley = ui.painter().layout_no_wrap(icon.codepoint.to_owned(), font, theme.muted);

    let pos = Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min;

    ui.painter().galley(pos, galley, theme.muted);
}

/// Status badge top-left, liked heart top-right. The "started" badge only shows
/// when no status is set, since every status already implies the user knows the title.
pub(crate) fn paint_marks(ui: &Ui, poster: Rect, marks: TileMarks, theme: &Theme, scale: f32) {
    let radius = 13.0 * scale;
    let inset = radius + 8.0 * scale;

    if let Some(status) = marks.library.status {
        let center = pos2(poster.left() + inset, poster.top() + inset);
        let icon = super::lists::status_icon(status);
        icon_badge(ui, theme, Badge { center, radius, icon, color: theme.title }, scale);
    } else if marks.watched {
        watched_badge(ui, poster, theme, scale);
    }

    if marks.library.liked {
        let center = pos2(poster.right() - inset, poster.top() + inset);
        icon_badge(ui, theme, Badge { center, radius, icon: ICON_FAVORITE, color: theme.liked }, scale);
    }
}

fn icon_badge(ui: &Ui, theme: &Theme, badge: Badge, scale: f32) {
    let Badge { center, radius, icon, color } = badge;
    ui.painter().circle_filled(center, radius, theme.badge_bg);

    let font = FontId::new(16.0 * scale, icon.font_family());
    let galley = ui.painter().layout_no_wrap(icon.codepoint.to_owned(), font, color);
    let pos = Align2::CENTER_CENTER.anchor_size(center, galley.size()).min;
    ui.painter().galley(pos, galley, color);
}

/// Play-icon badge, top-center: this media has been started at least once.
///
/// `scale` is [`UNSCALED`] for non-tile posters (e.g. the hero poster on the
/// media detail page), and the row/grid's [`card_scale`] for catalog tiles.
pub(crate) fn watched_badge(ui: &Ui, poster: Rect, theme: &Theme, scale: f32) {
    let radius = 13.0 * scale;
    let center = pos2(poster.center().x, poster.top() + radius + 8.0 * scale);
    ui.painter().circle_filled(center, radius, theme.badge_bg);

    let icon = ICON_PLAY_ARROW;
    let font = FontId::new(16.0 * scale, icon.font_family());
    let galley = ui.painter().layout_no_wrap(icon.codepoint.to_owned(), font, theme.title);

    let pos = Align2::CENTER_CENTER.anchor_size(center, galley.size()).min;
    ui.painter().galley(pos, galley, theme.title);
}

fn vote_badge(ui: &Ui, poster: Rect, vote: f32, theme: &Theme, scale: f32) {
    let text = format!("{vote:.1}");
    let font = theme.ui_font(theme.text_caption * scale);
    let galley = ui.painter().layout_no_wrap(text, font, theme.rate);

    let pad = vec2(12.0, 4.0) * scale;
    let margin = 6.0 * scale;
    let size = galley.size() + pad;
    let rect = Rect::from_min_size(pos2(poster.right() - size.x - margin, poster.bottom() - size.y - margin), size);

    ui.painter().rect_filled(rect, theme.rounding(theme.radius_badge), theme.badge_bg);
    ui.painter().galley(rect.min + pad * 0.5, galley, theme.rate);
}

/// A picture that has the proportions of `size`.
pub(crate) fn rounded_image<'a>(
    ui: &mut Ui,
    size: Vec2,
    theme: &Theme,
    texture: impl FnOnce() -> ImageSlot<'a>,
) -> Rect {
    fitted_image(ui, theme, size, Fit::Stretch, texture)
}

pub(crate) fn fitted_image<'a>(
    ui: &mut Ui,
    theme: &Theme,
    size: Vec2,
    fit: Fit,
    texture: impl FnOnce() -> ImageSlot<'a>,
) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if !in_load_window(ui, rect) {
        return rect;
    }

    paint_picture(ui, rect, texture(), fit, theme);
    rect
}

/// A title's own picture at full size with its watched and list marks, as its page and the head of its torrents and
/// releases show it.
pub(crate) fn marked_image(ui: &mut Ui, theme: &Theme, posters: Posters<'_>, picture: OwnPicture<'_>) -> Rect {
    let OwnPicture { title, poster, shape, size, marks } = picture;
    let rect = fitted_image(ui, theme, size, Fit::of(title).in_shape(shape), || posters.slot(poster));
    paint_marks(ui, rect, marks, theme, (size.x / MARKS_W).min(UNSCALED));

    rect
}

#[cfg(test)]
mod tests {
    use cinebox_core::{MediaKind, TmdbId};

    use super::*;
    use crate::title::plugin_card;

    const POSTER_PLACE: Vec2 = vec2(140.0, 210.0);

    #[test]
    fn only_a_poster_of_tmdb_in_the_shape_of_a_poster_is_not_cropped() {
        let card = plugin_card("news");
        let of_plugin = TitleRef::from(&card);
        let of_tmdb = TitleRef::Tmdb { kind: MediaKind::Movie, id: TmdbId::new(1) };

        assert_eq!(Fit::of(of_tmdb).in_shape(CardShape::Poster), Fit::Stretch);
        for (title, shape) in [
            (of_tmdb, CardShape::Wide),
            (of_tmdb, CardShape::Square),
            (of_plugin, CardShape::Poster),
            (of_plugin, CardShape::Wide),
        ] {
            assert_eq!(Fit::of(title).in_shape(shape), Fit::Crop, "{title:?} in {shape:?}");
        }
    }

    #[test]
    fn a_picture_takes_its_shape_from_the_poster_in_its_place() {
        assert_eq!(size_in_shape(POSTER_PLACE, CardShape::Poster), POSTER_PLACE);
        assert_eq!(size_in_shape(POSTER_PLACE, CardShape::Square), Vec2::splat(140.0));
        assert_eq!(size_in_shape(POSTER_PLACE, CardShape::Wide), vec2(224.0, 126.0));
    }

    #[test]
    fn a_picture_with_the_proportions_of_its_place_is_shown_whole() {
        assert_eq!(cropped(vec2(500.0, 750.0), POSTER_PLACE), WHOLE);
    }

    #[test]
    fn a_picture_too_wide_for_its_place_loses_its_sides() {
        let shown = cropped(vec2(400.0, 300.0), POSTER_PLACE);

        // With its height of 300, the place has room for 200 of its 400 columns.
        assert_eq!(shown, Rect::from_min_max(pos2(0.25, 0.0), pos2(0.75, 1.0)));
    }

    #[test]
    fn a_picture_too_high_for_its_place_loses_its_top_and_bottom() {
        let shown = cropped(vec2(100.0, 400.0), Vec2::splat(140.0));

        assert_eq!(shown, Rect::from_min_max(pos2(0.0, 0.375), pos2(1.0, 0.625)));
    }

    #[test]
    fn a_place_without_a_size_crops_nothing() {
        assert_eq!(cropped(vec2(100.0, 400.0), Vec2::ZERO), WHOLE);
    }

    #[test]
    fn card_scale_floors_at_todays_size_on_narrow_windows() {
        assert_eq!(card_scale(600.0), 1.0);
        assert_eq!(card_scale(750.0), 1.0);
    }

    #[test]
    fn card_scale_grows_between_floor_and_ceiling() {
        let narrow = card_scale(900.0);
        let default_window = card_scale(1248.0);
        let wide = card_scale(1900.0);

        assert!(narrow > 1.0, "narrow={narrow}");
        assert!(default_window > narrow, "default={default_window}");
        assert!(wide > default_window, "wide={wide}");
    }

    #[test]
    fn card_scale_caps_beyond_ceiling() {
        assert_eq!(card_scale(1900.0), card_scale(4000.0));
    }
}
