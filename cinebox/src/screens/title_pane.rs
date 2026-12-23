//! The title beside or above a list of its releases.

use cinebox_core::{MediaDetails, MediaKind, Section, TmdbId};
use egui::{Rect, Ui, Vec2, pos2};

use crate::platform::Compact;
use crate::screens::media;
use crate::services::Services;
use crate::theme::Theme;
use crate::widgets::{heading, intro, poster, rating, scroll, text};

/// Between the title's pane and the list.
const PANE_GAP: f32 = 12.0;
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
    pub t: f32,
}

/// Where the title's pane and the release list go.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Panes {
    pub movie: Rect,
    pub list: Rect,
}

/// Poster and text sizes of the title on this page.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeadSizes {
    pub poster: Vec2,
    pub title: f32,
    pub head: f32,
}

#[derive(Debug, Clone)]
pub(crate) struct MovieBits {
    pub title: String,

    pub overview: Option<String>,

    pub year: Option<u16>,

    pub vote: Option<f32>,

    pub certification: Option<String>,

    pub poster_path: Option<String>,

    pub backdrop_path: Option<String>,

    pub number_of_seasons: Option<u32>,

    pub section: Section,

    /// Precomputed "year, country | country" line for the left pane.
    pub head_line: String,

    /// Precomputed ", "-joined genres line; empty when there are none.
    pub genres_line: String,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TitlePane<'a> {
    pub kind: MediaKind,
    pub id: TmdbId,
    pub movie: &'a MovieBits,
}

impl MovieBits {
    pub(crate) fn from_details(details: &MediaDetails) -> Self {
        let genres: Vec<&str> = details.genres.iter().take(3).map(String::as_str).collect();

        Self {
            title: details.title.clone(),
            overview: details.overview.clone(),
            year: details.year,
            vote: details.vote,
            certification: details.certification.clone(),
            poster_path: details.poster_path.clone(),
            backdrop_path: details.backdrop_path.clone(),
            number_of_seasons: details.number_of_seasons,
            section: cinebox_tmdb::classify(details.kind, &details.genre_ids, details.original_language.as_deref()),
            head_line: head_line(details.year, &details.countries),
            genres_line: genres.join(", "),
        }
    }
}

impl TitlePane<'_> {
    pub(crate) fn show(&self, ui: &mut Ui, look: Look<'_>, page: Page) {
        let poster = poster_size(look.theme, page);

        match page.compact {
            None => self.left_pane(ui, look, poster),
            Some(Compact::Short) => self.short_column(ui, look, poster),
            Some(Compact::Narrow) => self.narrow_head(ui, look, poster),
        }
    }

    /// The title's pane beside the list on the TV and the desktop.
    fn left_pane(&self, ui: &mut Ui, look: Look<'_>, poster: Vec2) {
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
                        self.movie.vote,
                        None, // MovieBits doesn't carry TMDB status
                        self.movie.certification.as_deref(),
                    );

                    if self.movie.genres_line.is_empty() {
                        return;
                    }

                    ui.add_space(6.0);
                    ui.label(text::note(theme, &self.movie.genres_line));
                });
            });

            let Some(overview) = self.movie.overview.as_deref() else {
                return;
            };

            ui.add_space(18.0);
            ui.label(text::plain(overview, overview_size, theme.body));
        });
    }

    /// On a phone on its side: a column as wide as the poster, the names under it.
    fn short_column(&self, ui: &mut Ui, look: Look<'_>, poster: Vec2) {
        let theme = look.theme;
        let sizes = head_sizes(theme, Some(Compact::Short));

        scroll::vertical(ui, "torrent-movie", |ui| {
            self.movie_poster(ui, look, poster);
            ui.add_space(8.0);
            self.movie_names(ui, theme, sizes);

            if self.movie.genres_line.is_empty() {
                return;
            }

            ui.add_space(4.0);
            ui.label(text::note(theme, &self.movie.genres_line));
        });
    }

    /// On an upright phone: a small poster with the names beside it, above the list.
    fn narrow_head(&self, ui: &mut Ui, look: Look<'_>, poster: Vec2) {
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

    fn movie_poster(&self, ui: &mut Ui, look: Look<'_>, size: Vec2) {
        let Look { svc, theme } = look;
        let marks = svc.tile_marks(self.kind, self.id);

        poster::marked_image(ui, theme, size, marks, || {
            svc.images.poster_path(self.movie.poster_path.as_deref(), svc.settings.tmdb.poster_size)
        });
    }

    /// The head line over the title, at the sizes the media page's hero grows from.
    fn movie_names(&self, ui: &mut Ui, theme: &Theme, sizes: HeadSizes) {
        let names = heading::Names {
            head: &self.movie.head_line,
            title: &self.movie.title,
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
        Some(Compact::Narrow) => HeadSizes { poster: NARROW_POSTER, title: theme.text_display, head: theme.text_small },
        None | Some(Compact::Short) => HeadSizes {
            poster: Vec2::new(theme.explorer_poster_w, theme.explorer_poster_h),
            title: theme.text_display,
            head: theme.text_section,
        },
    }
}

/// The poster shrinks from the media page's hero as the page opens.
fn poster_size(theme: &Theme, page: Page) -> Vec2 {
    let t = page.t;
    let from = media::hero_poster(theme, page.compact, page.full.height());
    let to = head_sizes(theme, page.compact).poster;

    Vec2::new(intro::lerp(from.x, to.x, t), intro::lerp(from.y, to.y, t))
}

/// The title's pane beside the list, on an upright phone above it; on a phone both keep a gap under the title bar.
#[must_use]
pub(crate) fn panes(theme: &Theme, page: Page) -> Panes {
    let Page { full, compact, .. } = page;
    let (left_w, top) = match compact {
        None => (theme.explorer_left, full.top()),
        Some(Compact::Short) => (SHORT_COLUMN_W, full.top() + PANE_GAP),
        Some(Compact::Narrow) => {
            let head = Vec2::new(full.width(), poster_size(theme, page).y);
            let movie = Rect::from_min_size(pos2(full.left(), full.top() + PANE_GAP), head);
            let list = Rect::from_min_max(pos2(full.left(), movie.bottom() + PANE_GAP), full.right_bottom());

            return Panes { movie, list };
        }
    };

    let movie = Rect::from_min_size(pos2(full.left(), top), Vec2::new(left_w, full.bottom() - top));
    let list = Rect::from_min_max(pos2(movie.right() + PANE_GAP, top), full.right_bottom());

    Panes { movie, list }
}
