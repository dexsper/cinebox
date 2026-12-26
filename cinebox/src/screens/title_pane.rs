//! The title beside or above a list of its releases.

use cinebox_core::MediaDetails;
use egui::{Context, Rect, Ui, Vec2, pos2};

use crate::platform::{self, Compact};
use crate::screens::hero;
use crate::screens::play::WatchCard;
use crate::screens::torrents::LIST_APPEARS_AT;
use crate::services::Services;
use crate::theme::Theme;
use crate::title::PluginCard;
use crate::widgets::poster::{self, OwnPicture};
use crate::widgets::{heading, intro, rail, rating, scroll, text};

/// Between the title's pane and the list.
const PANE_GAP: f32 = 12.0;
/// Of a list with every button of its toolbar in view.
const LIST_W: f32 = 670.0;
/// The title's poster above the list on an upright phone.
const NARROW_POSTER: Vec2 = Vec2::new(96.0, 144.0);
// On a phone on its side: wider than the poster, so the names under it do not break inside a word.
const SHORT_COLUMN_W: f32 = 184.0;

/// What everything on a page is painted with.
#[derive(Clone, Copy)]
pub(crate) struct Look<'a> {
    pub svc: &'a Services,
    pub theme: &'a Theme,
}

/// The page's area, the screen it lays out for and how far its intro has run.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Page {
    pub full: Rect,
    pub compact: Option<Compact>,

    /// Of the title's pane beside the list once the intro has run: see [`pane_width`].
    pub pane_w: f32,

    pub t: f32,
}

impl Page {
    /// All the room left in `ui`.
    pub(crate) fn fill(ui: &mut Ui, theme: &Theme, t: f32) -> Self {
        let full = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(full);

        let ctx = ui.ctx();

        Self { full, compact: platform::compact(ctx), pane_w: pane_width(ctx, theme, full.width()), t }
    }

    /// What the title's pane has given up by now: all of it once the list is there. It comes off the poster, so the
    /// names beside it always have the same room.
    fn given_up(self, theme: &Theme) -> f32 {
        (theme.explorer_left - self.pane_w) * (self.t / LIST_APPEARS_AT).min(1.0)
    }
}

/// Where the title's pane and the release list go.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Panes {
    pub movie: Rect,
    pub list: Rect,
}

impl Panes {
    /// Where the list goes once the title is `shown`: on an upright phone right under it, since a wide picture with
    /// short names takes less room than a poster.
    #[must_use]
    pub(crate) fn list_after(self, shown: Rect, compact: Option<Compact>) -> Rect {
        match compact {
            None | Some(Compact::Short) => self.list,
            Some(Compact::Narrow) => {
                let title_bottom = shown.bottom().min(self.movie.bottom());

                self.list.with_min_y(title_bottom + PANE_GAP)
            }
        }
    }
}

/// Text sizes of the title on this page.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeadSizes {
    pub title: f32,
    pub head: f32,
}

#[derive(Debug, Clone)]
pub(crate) struct MovieBits {
    /// The title as it is marked and played, with its name and poster.
    pub card: WatchCard,

    pub overview: Option<String>,

    pub certification: Option<String>,

    pub backdrop_path: Option<String>,

    pub number_of_seasons: Option<u32>,

    /// Precomputed "year, country | country" line for the left pane.
    pub head_line: String,

    /// Under the title where there is room: its genres, or what a plugin notes of its card. May be empty.
    pub note_line: String,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TitlePane<'a> {
    pub movie: &'a MovieBits,
}

impl MovieBits {
    pub(crate) fn from_details(details: &MediaDetails) -> Self {
        let genres: Vec<&str> = details.genres.iter().take(3).map(String::as_str).collect();

        Self {
            card: WatchCard::from_details(details),
            overview: details.overview.clone(),
            certification: details.certification.clone(),
            backdrop_path: details.backdrop_path.clone(),
            number_of_seasons: details.number_of_seasons,
            head_line: head_line(details.year, &details.countries),
            note_line: genres.join(", "),
        }
    }

    pub(crate) fn from_card(card: &PluginCard) -> Self {
        Self {
            card: WatchCard::Plugin(Box::new(card.clone())),
            overview: None,
            certification: None,
            backdrop_path: None,
            number_of_seasons: None,
            head_line: String::new(),
            note_line: card.note.clone().unwrap_or_default(),
        }
    }

    fn vote(&self) -> Option<f32> {
        match &self.card {
            WatchCard::Tmdb { item, .. } => item.vote,
            WatchCard::Plugin(_) => None,
        }
    }
}

impl TitlePane<'_> {
    pub(crate) fn show(self, ui: &mut Ui, look: Look<'_>, page: Page) {
        let poster = poster_size(look.theme, page);

        match page.compact {
            None => self.left_pane(ui, look, poster, page),
            Some(Compact::Short) => self.short_column(ui, look, poster),
            Some(Compact::Narrow) => self.narrow_head(ui, look, poster),
        }
    }

    /// The title's pane beside the list on the TV and the desktop.
    fn left_pane(self, ui: &mut Ui, look: Look<'_>, poster: Vec2, page: Page) {
        let theme = look.theme;
        let overview_size = theme.text_small * 1.5;

        scroll::vertical(ui, "torrent-movie", |ui| {
            // The order of the hero on the media page, in a narrow column.
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                self.movie_poster(ui, look, poster);

                ui.vertical(|ui| {
                    ui.set_max_width(ui.available_width());
                    self.movie_names(ui, theme, head_sizes(theme, None));
                    ui.add_space(8.0);

                    rating::row(
                        ui,
                        theme,
                        self.movie.vote(),
                        None, // MovieBits doesn't carry TMDB status
                        self.movie.certification.as_deref(),
                    );

                    if self.movie.note_line.is_empty() {
                        return;
                    }

                    ui.add_space(6.0);
                    ui.label(text::note(theme, &self.movie.note_line));
                });
            });

            let Some(overview) = self.movie.overview.as_deref() else {
                return;
            };

            // As it will be in the end: the intro starts with a wider pane, and its large poster widens the column.
            if page.pane_w < theme.explorer_left {
                ui.set_max_width(page.pane_w - f32::from(scroll::SCROLL_GUTTER));
            }

            ui.add_space(18.0);
            ui.label(text::plain(overview, overview_size, theme.body));
        });
    }

    /// On a phone on its side: a column as wide as the poster, the names under it.
    fn short_column(self, ui: &mut Ui, look: Look<'_>, poster: Vec2) {
        let theme = look.theme;
        let sizes = head_sizes(theme, Some(Compact::Short));

        scroll::vertical(ui, "torrent-movie", |ui| {
            self.movie_poster(ui, look, poster);
            ui.add_space(8.0);
            self.movie_names(ui, theme, sizes);

            if self.movie.note_line.is_empty() {
                return;
            }

            ui.add_space(4.0);
            ui.label(text::note(theme, &self.movie.note_line));
        });
    }

    /// On an upright phone, above the list. Not taller than a poster, so that the list keeps its room.
    fn narrow_head(self, ui: &mut Ui, look: Look<'_>, poster: Vec2) {
        match &self.movie.card {
            WatchCard::Tmdb { .. } => self.narrow_row(ui, look, poster),
            // A plugin names its cards at any length.
            WatchCard::Plugin(_) => {
                scroll::vertical_capped(ui, "torrent-movie", poster.y, |ui| self.narrow_row(ui, look, poster));
            }
        }
    }

    /// A small poster with the names beside it.
    fn narrow_row(self, ui: &mut Ui, look: Look<'_>, poster: Vec2) {
        let theme = look.theme;
        let sizes = head_sizes(theme, Some(Compact::Narrow));

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = PANE_GAP;
            self.movie_poster(ui, look, poster);

            let column_w = ui.available_width();
            ui.vertical(|ui| {
                ui.set_width(column_w);
                self.movie_names(ui, theme, sizes);
            });
        });
    }

    /// `size` is that of a poster. A picture of another shape is as wide, so that the names beside it keep their room.
    fn movie_poster(self, ui: &mut Ui, look: Look<'_>, size: Vec2) {
        let Look { svc, theme } = look;
        let card = &self.movie.card;
        let shape = card.shape();
        let shaped = poster::size_in_shape(size, shape);
        let size = shaped * (size.x / shaped.x);
        let title = card.id();
        let picture = OwnPicture { title, poster: card.poster(), shape, size, marks: svc.tile_marks(title) };

        poster::marked_image(ui, theme, svc.posters(), picture);
    }

    /// The head line over the title, at the sizes the media page's hero grows from.
    fn movie_names(self, ui: &mut Ui, theme: &Theme, sizes: HeadSizes) {
        let names = heading::Names {
            head: &self.movie.head_line,
            title: self.movie.card.title(),
            head_size: sizes.head,
            title_size: sizes.title,
            gap: heading::NAMES_GAP,
        };

        heading::names(ui, theme, &names);
    }
}

fn head_line(year: Option<u16>, countries: &[String]) -> String {
    let mut parts = Vec::new();

    if let Some(year) = year {
        parts.push(year.to_string());
    }

    if !countries.is_empty() {
        let countries = countries.iter().take(5).cloned().collect::<Vec<_>>().join(" | ");
        parts.push(countries);
    }

    parts.join(", ")
}

/// Also where the media page's hero grows back from on Back.
#[must_use]
pub(crate) fn head_sizes(theme: &Theme, compact: Option<Compact>) -> HeadSizes {
    match compact {
        Some(Compact::Narrow) => HeadSizes { title: theme.text_display, head: theme.text_small },
        None | Some(Compact::Short) => HeadSizes { title: theme.text_display, head: theme.text_section },
    }
}

/// Of the title's pane beside the list on a page `page_w` wide. In a small window it makes room for the side menu, so
/// that the list keeps its own.
#[must_use]
pub(crate) fn pane_width(ctx: &Context, theme: &Theme, page_w: f32) -> f32 {
    let widest = theme.explorer_left;
    // In hand the page of a title takes the whole screen.
    if platform::profile(ctx).is_handheld() {
        return widest;
    }

    (page_w - PANE_GAP - LIST_W).clamp(widest - rail::WIDTH, widest)
}

/// The poster once the page has opened, also where the media page's hero grows back from on Back.
#[must_use]
pub(crate) fn poster_at_rest(theme: &Theme, compact: Option<Compact>, pane_w: f32) -> Vec2 {
    narrowed(usual_poster(theme, compact), theme.explorer_left - pane_w)
}

/// In a pane that gives nothing up.
fn usual_poster(theme: &Theme, compact: Option<Compact>) -> Vec2 {
    match compact {
        Some(Compact::Narrow) => NARROW_POSTER,
        None | Some(Compact::Short) => Vec2::new(theme.explorer_poster_w, theme.explorer_poster_h),
    }
}

/// Of the same proportions.
fn narrowed(poster: Vec2, by: f32) -> Vec2 {
    poster * ((poster.x - by) / poster.x)
}

/// The poster shrinks from the media page's hero as the page opens.
fn poster_size(theme: &Theme, page: Page) -> Vec2 {
    let t = page.t;
    let from = hero::hero_poster(theme, page.compact, page.full.height());
    let to = usual_poster(theme, page.compact);
    let usual = Vec2::new(intro::lerp(from.x, to.x, t), intro::lerp(from.y, to.y, t));

    narrowed(usual, page.given_up(theme))
}

/// The title's pane beside the list, on an upright phone above it; on a phone both keep a gap under the title bar.
#[must_use]
pub(crate) fn panes(theme: &Theme, page: Page) -> Panes {
    let Page { full, compact, .. } = page;
    let (movie_w, list_left, top) = match compact {
        None => (theme.explorer_left - page.given_up(theme), page.pane_w, full.top()),
        Some(Compact::Short) => (SHORT_COLUMN_W, SHORT_COLUMN_W, full.top() + PANE_GAP),
        Some(Compact::Narrow) => {
            let head = Vec2::new(full.width(), poster_size(theme, page).y);
            let movie = Rect::from_min_size(pos2(full.left(), full.top() + PANE_GAP), head);
            let list = Rect::from_min_max(pos2(full.left(), movie.bottom() + PANE_GAP), full.right_bottom());

            return Panes { movie, list };
        }
    };

    let movie = Rect::from_min_size(pos2(full.left(), top), Vec2::new(movie_w, full.bottom() - top));
    let list = Rect::from_min_max(pos2(full.left() + list_left + PANE_GAP, top), full.right_bottom());

    Panes { movie, list }
}

#[cfg(test)]
mod tests {
    use egui::vec2;

    use super::*;

    #[test]
    fn the_list_of_an_upright_phone_begins_under_the_title_and_never_below_a_poster() {
        let theme = Theme::dark();
        let compact = Some(Compact::Narrow);
        let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(390.0, 800.0));
        let panes = panes(&theme, Page { full, compact, pane_w: theme.explorer_left, t: 1.0 });
        let list_under = |height| {
            let shown = panes.movie.with_max_y(panes.movie.top() + height);

            panes.list_after(shown, compact)
        };

        assert_eq!(list_under(54.0).top(), panes.movie.top() + 54.0 + PANE_GAP);
        assert_eq!(list_under(NARROW_POSTER.y), panes.list);
        assert_eq!(list_under(400.0), panes.list);
    }

    #[test]
    fn the_menu_takes_its_width_from_the_title_while_the_list_has_none_to_spare() {
        let theme = Theme::dark();
        let pane_w = |page_w| pane_width(&Context::default(), &theme, page_w);
        let narrowest = theme.explorer_left - rail::WIDTH;

        assert_eq!(pane_w(708.0), narrowest, "the smallest window");
        assert_eq!(pane_w(LIST_W + PANE_GAP + narrowest), narrowest);
        assert_eq!(pane_w(LIST_W + PANE_GAP + theme.explorer_left), theme.explorer_left);
        assert_eq!(pane_w(1188.0), theme.explorer_left, "a window of the usual size");
    }

    #[test]
    fn the_names_beside_a_smaller_poster_keep_their_room() {
        let theme = Theme::dark();
        let names_w = |pane_w, t| {
            let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(708.0, 600.0));
            let page = Page { full, compact: None, pane_w, t };

            panes(&theme, page).movie.width() - poster_size(&theme, page).x
        };

        for t in [0.0, 0.1, LIST_APPEARS_AT, 1.0] {
            let (narrow, wide) = (names_w(280.0, t), names_w(theme.explorer_left, t));
            assert!((narrow - wide).abs() < 0.01, "{narrow} and {wide} at {t}");
        }
    }
}
