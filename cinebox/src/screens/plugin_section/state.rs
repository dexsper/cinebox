//! One section: what is shown, what is chosen in its filters, and what is on its way.

use std::convert::Infallible;
use std::sync::Arc;

use cinebox_plugins::{Filters, Language, Registry, SectionId};
use egui::{Id, Ui, UiBuilder};
use egui_async::Bind;
use tracing::warn;

use super::filters::SectionFilters;
use super::load::{Content, Lifetime, Opened, Opening, SectionCall};
use crate::app::nav::NavAction;
use crate::i18n::errors::UserError;
use crate::screens::paged::{self, GridView};
use crate::screens::tile;
use crate::services::Services;
use crate::services::jobs::JobError;
use crate::services::plugins::{Basis, Plugins};
use crate::theme::Theme;
use crate::title::TitleId;
use crate::widgets::page_state::ErrorChoice;
use crate::widgets::{heading, scroll};

const FILTERS_BOTTOM: f32 = 12.0;

/// How many pages of an old grid are loaded again. The ones after them follow when the user gets there.
const MAX_RENEWED_PAGES: usize = 3;

/// The same while the grid begins in view. All pages near the view are loaded again then, and there are more of them the
/// less is on each. Of a plugin that has next to nothing on its pages the titles after these stay as they were.
const MAX_RENEWED_PAGES_AT_TOP: usize = 12;

pub(super) struct SectionState {
    id: SectionId,

    basis: Basis,

    filters: SectionFilters,

    /// The plugin computes its filters, and has not since `basis` changed.
    lacks_filters: bool,

    shown: Shown,

    /// Everything from the first page on: what is shown first, or what replaces it.
    opening: Bind<Opened, Infallible>,

    /// It was not shown yet. The page may still be scrolled as an earlier state of the section has left it.
    is_first_frame: bool,

    /// How often everything was loaded from the start. The page is another one each time, so it begins at its top and
    /// every shelf with its first card, and the D-pad does not stay on a tile that is another title now.
    generation: u32,
}

/// What is below the filters.
enum Shown {
    /// The first cards are not there yet.
    Nothing,

    /// They cannot be loaded.
    Failed(JobError),

    Ready {
        content: Content,

        /// How long the content is new.
        lifetime: Lifetime,

        /// It was not new any more when the user came to it, and it is not asked for again yet.
        is_old: bool,
    },
}

/// What the top of the page says, whatever is below it.
#[derive(Clone, Copy)]
struct Top<'a> {
    title: &'a str,

    /// Of the filters.
    language: Language,
}

/// What the user did in a frame.
#[derive(Default)]
struct Outcome {
    action: Option<NavAction>,
    is_filter_changed: bool,
    is_retry_clicked: bool,
    is_page_wanted: bool,
}

impl SectionState {
    #[must_use]
    pub(super) fn new(id: SectionId) -> Self {
        let mut opening = Bind::new(true);
        opening.set_abort(true);

        Self {
            id,
            basis: Basis::default(),
            filters: SectionFilters::default(),
            lacks_filters: false,
            shown: Shown::Nothing,
            opening,
            is_first_frame: true,
            generation: 0,
        }
    }

    /// One that shows a grid.
    #[cfg(test)]
    #[must_use]
    pub(super) fn with_cards(id: SectionId, count: usize) -> Self {
        let cards = (0..count).map(|number| Box::new(crate::title::plugin_card(&number.to_string())));
        let cards = cards.map(super::card::SectionCard::Plugin).collect();
        let grid = paged::PagedGrid::seeded(cards, paged::Source::Local);
        let content = Content::Grid(Box::new(grid));

        Self { shown: Shown::Ready { content, lifetime: Lifetime::begin(None), is_old: false }, ..Self::new(id) }
    }

    #[must_use]
    pub(super) fn id(&self) -> &SectionId {
        &self.id
    }

    #[must_use]
    pub(super) fn is(&self, id: &SectionId) -> bool {
        self.id == *id
    }

    #[must_use]
    pub(super) fn card_count(&self) -> usize {
        match &self.shown {
            Shown::Nothing | Shown::Failed(_) => 0,
            Shown::Ready { content, .. } => content.card_count(),
        }
    }

    /// Before the first [`Self::ui`], and before the first one after [`Self::leave`].
    pub(super) fn enter(&mut self) {
        match &mut self.shown {
            Shown::Nothing => {}
            // Another try is what coming back to a failed page is for.
            Shown::Failed(_) => self.shown = Shown::Nothing,
            Shown::Ready { content, lifetime, is_old } => {
                content.retry();
                *is_old = lifetime.is_over();
            }
        }
    }

    /// Stops whatever is on its way. What is there stays.
    pub(super) fn leave(&mut self) {
        self.opening.clear();

        if let Shown::Ready { content, .. } = &mut self.shown {
            content.cancel();
        }
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme, title: &str) -> Option<NavAction> {
        let registry = svc.plugins.registry()?;
        let language = svc.plugins.language()?;

        self.follow(&svc.plugins);
        self.take_opened();
        self.renew_if_old(registry);

        // Its own, or the tiles after a new start would be the same widgets as those before it.
        let own_id = UiBuilder::new().id(Id::new((&self.id, self.generation)));
        let out = ui.scope_builder(own_id, |ui| self.page(ui, svc, theme, Top { title, language })).inner;

        if out.is_retry_clicked {
            self.shown = Shown::Nothing;
        }

        if out.is_filter_changed {
            self.start_over();
        }

        if matches!(self.shown, Shown::Nothing) && !self.opening.is_pending() {
            self.open(registry);
        }

        if out.is_page_wanted {
            self.load_next_page(registry);
        }

        out.action
    }

    /// Forgets everything that the plugin would not say again.
    fn follow(&mut self, plugins: &Plugins) {
        if !self.basis.has_changed(plugins, &self.id.plugin) {
            return;
        }

        if self.basis.plugin().is_some() {
            self.take_filters();
        }

        self.start_over();
    }

    /// Those that the plugin declares. If it computes them, the old ones stay until then, with what is chosen in them.
    fn take_filters(&mut self) {
        let declared = self.declared_filters().cloned();
        self.lacks_filters = matches!(declared, Some(Filters::Computed));

        self.filters = match declared {
            Some(Filters::Computed) => return,
            Some(Filters::Fixed(fixed)) => SectionFilters::new(fixed, &self.filters.chosen()),
            _ => SectionFilters::default(),
        };
    }

    /// `None` when the plugin has no such section.
    fn declared_filters(&self) -> Option<&Filters> {
        let mut sections = self.basis.plugin()?.manifest().sections.iter();

        sections.find(|section| section.id == self.id.section).map(|section| &section.filters)
    }

    /// From the top of the first page, with nothing to show until it is there.
    fn start_over(&mut self) {
        self.leave();
        self.shown = Shown::Nothing;
        self.generation += 1;
    }

    fn take_opened(&mut self) {
        let Some(Ok(opened)) = self.opening.take() else { return };

        match &self.shown {
            Shown::Nothing | Shown::Failed(_) => self.show(opened),
            Shown::Ready { .. } => self.renew(opened),
        }
    }

    fn show(&mut self, opened: Opened) {
        let Opened { filters, shown, pages: _ } = opened;

        if let Some(filters) = filters {
            self.filters = filters;
            self.lacks_filters = false;
        }

        self.shown = match shown {
            Ok((content, lifetime)) => Shown::Ready { content, lifetime, is_old: false },
            Err(error) => Shown::Failed(error),
        };
    }

    /// Puts what was loaded again in the place of what is shown.
    fn renew(&mut self, mut opened: Opened) {
        let Shown::Ready { content: old, .. } = &self.shown else { return };

        let new = match &mut opened.shown {
            Ok((new, _)) => new,
            // As with the shelves of TMDB, what is there is better than an error, and it stays with the filters it was
            // loaded with. It is tried again on the next visit.
            Err(error) => {
                warn!(section = ?self.id, %error, "a section of a plugin stays as it was");
                return;
            }
        };

        let is_cut_short = old.pages_to_view() > opened.pages;

        // The user has gone on to pages that were not loaded again. They stay for this visit.
        if is_cut_short && !old.is_at_top() {
            return;
        }

        let is_same_list = opened.filters.as_ref().is_none_or(|filters| filters.chosen() == self.filters.chosen());
        if is_same_list {
            if is_cut_short {
                new.keep_rest_of(old);
            }

            new.take_place_of(old);
        } else {
            // The option that was chosen is gone.
            self.generation += 1;
        }

        self.show(opened);
    }

    /// Loads what is shown once more after it was left for too long. Until that is there it stays, and if the user is
    /// further down than what is loaded again, it stays until the user has come back up.
    fn renew_if_old(&mut self, registry: &Arc<Registry>) {
        let Shown::Ready { content, is_old, .. } = &mut self.shown else { return };

        if !*is_old {
            return;
        }

        let Some(pages) = pages_to_renew(content) else { return };

        *is_old = false;
        let place = content.place().map(TitleId::from);
        let has_computed_filters = self.declared_filters() == Some(&Filters::Computed);
        let call = self.call(registry);

        self.opening.request(Opening { call, has_computed_filters, pages, place }.run());
    }

    fn open(&mut self, registry: &Arc<Registry>) {
        let call = self.call(registry);
        let opening = Opening { call, has_computed_filters: self.lacks_filters, pages: 1, place: None };

        self.opening.request(opening.run());
    }

    fn load_next_page(&mut self, registry: &Arc<Registry>) {
        let call = self.call(registry);
        let Shown::Ready { content: Content::Grid(grid), .. } = &mut self.shown else { return };

        grid.request(|number| call.next_page(number));
    }

    fn call(&self, registry: &Arc<Registry>) -> SectionCall {
        let chosen = self.filters.chosen();

        SectionCall { registry: Arc::clone(registry), section: self.id.clone(), chosen }
    }

    fn page(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme, top: Top<'_>) -> Outcome {
        let mut out = Outcome::default();
        let is_renewing = self.opening.is_pending();
        let is_scroll_reset = std::mem::take(&mut self.is_first_frame);

        let Self { id, filters, shown, generation, .. } = self;
        let salt = ("plugin-section", &*id, *generation);
        let is_filter_changed = &mut out.is_filter_changed;
        let mut header = |page_ui: &mut Ui| *is_filter_changed = header(page_ui, theme, id, top, filters);

        match shown {
            Shown::Ready { content: Content::Grid(grid), .. } => {
                let shape = tile::shape_of(&grid.items);
                let view = GridView { scroll_salt: salt, is_scroll_reset, header, shape, is_renewing };
                let grid_out = grid.ui(ui, svc, theme, view);

                out.action = grid_out.action;
                out.is_page_wanted = grid_out.is_page_wanted;
            }
            Shown::Ready { content: Content::Shelves(shelves), .. } => scroll::page(ui, salt, is_scroll_reset, |ui| {
                header(ui);

                if shelves.is_empty() {
                    paged::empty_grid(ui, theme, None, false);
                    return;
                }

                out.action = shelves.ui(ui, svc, theme, Id::new(salt));
            }),
            Shown::Nothing | Shown::Failed(_) => scroll::page(ui, salt, is_scroll_reset, |ui| {
                header(ui);

                let error = shown.error().map(UserError::from);
                let choice = paged::empty_grid(ui, theme, error.as_ref(), true);
                out.is_retry_clicked = choice == Some(ErrorChoice::Retry);
                out.action = choice.and_then(ErrorChoice::nav);
            }),
        }

        out
    }
}

/// `None` while the user is further down than what is loaded again.
fn pages_to_renew(content: &Content) -> Option<usize> {
    let near = content.pages_to_view();

    if near > MAX_RENEWED_PAGES && !content.is_at_top() {
        return None;
    }

    let wanted = near.clamp(MAX_RENEWED_PAGES, MAX_RENEWED_PAGES_AT_TOP);

    Some(content.page_count().min(wanted))
}

impl Shown {
    fn error(&self) -> Option<&JobError> {
        match self {
            Self::Failed(error) => Some(error),
            Self::Nothing | Self::Ready { .. } => None,
        }
    }
}

/// One widget whatever is in it, or the tiles would get other ids once there are filters. `true` when another option was
/// chosen in one.
fn header(page: &mut Ui, theme: &Theme, section: &SectionId, top: Top<'_>, filters: &mut SectionFilters) -> bool {
    // Its own, or the filters of all sections would scroll sideways as one.
    let own_id = UiBuilder::new().id(Id::new(("plugin-section-top", section)));

    let shown = page.scope_builder(own_id, |ui| {
        heading::page(ui, theme, top.title);

        if filters.is_empty() {
            return false;
        }

        let is_changed = filters.ui(ui, theme, top.language);
        ui.add_space(FILTERS_BOTTOM);

        is_changed
    });

    shown.inner
}
