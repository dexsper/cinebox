//! What a section shows, as its plugin gives it.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use cinebox_plugins::{CallError, Card, PluginId, Registry, SectionContent, SectionId, SectionPage, SectionRequest};

use super::card::SectionCard;
use super::filters::{Chosen, SectionFilters};
use super::shelves::Shelves;
use crate::screens::paged::{GridPage, PagedGrid, Rest};
use crate::screens::tile::Tiled as _;
use crate::services::jobs::JobError;
use crate::title::{TitleId, TitleRef};

/// For a plugin that did not say how long its answer lasts: time enough to look at a few cards and come back to the
/// same page, while after a film it is loaded anew.
const DEFAULT_AGE: Duration = Duration::from_mins(10);

pub(super) enum Content {
    Grid(Box<PagedGrid<SectionCard>>),

    /// All there is: a page of shelves has no next one.
    Shelves(Shelves),
}

/// How long an answer is shown again without asking the plugin.
#[derive(Debug, Clone, Copy)]
pub(super) struct Lifetime {
    since: SystemTime,
    age: Duration,
}

/// Asks the plugin of a section, always with the same filters.
#[derive(Debug, Clone)]
pub(super) struct SectionCall {
    pub registry: Arc<Registry>,

    pub section: SectionId,

    pub chosen: Chosen,
}

/// What a section is made of when it is opened, or made anew.
pub(super) struct Opening {
    pub call: SectionCall,

    /// Its plugin computes the filters, and they come first: the cards depend on what is chosen in them.
    pub has_computed_filters: bool,

    /// How many pages of a grid to load.
    pub pages: usize,

    /// The title that the user is at, when a grid is made anew. If so much has come in front of it that it is not on
    /// these pages, the next one is loaded too.
    pub place: Option<TitleId>,
}

pub(super) struct Opened {
    /// `None` if they were not computed anew.
    pub filters: Option<SectionFilters>,

    /// As in [`Opening::pages`].
    pub pages: usize,

    pub shown: Result<(Content, Lifetime), JobError>,
}

impl Content {
    #[must_use]
    pub(super) fn card_count(&self) -> usize {
        match self {
            Self::Grid(grid) => grid.items.len(),
            Self::Shelves(shelves) => shelves.card_count(),
        }
    }

    #[must_use]
    pub(super) fn page_count(&self) -> usize {
        match self {
            Self::Grid(grid) => grid.page_count(),
            Self::Shelves(_) => 1,
        }
    }

    /// How many pages, from the first one on, hold all that was near the view in the last frame.
    #[must_use]
    pub(super) fn pages_to_view(&self) -> usize {
        match self {
            Self::Grid(grid) => grid.pages_to_view(),
            Self::Shelves(_) => 1,
        }
    }

    /// Whether the last frame showed where the content begins. Shelves are all one page, so it does not matter there.
    #[must_use]
    pub(super) fn is_at_top(&self) -> bool {
        match self {
            Self::Grid(grid) => grid.is_at_top(),
            Self::Shelves(_) => true,
        }
    }

    /// The title that the user is at, for [`Opening::place`].
    #[must_use]
    pub(super) fn place(&self) -> Option<TitleRef<'_>> {
        match self {
            Self::Grid(grid) => grid.place().map(SectionCard::id),
            Self::Shelves(_) => None,
        }
    }

    /// As [`PagedGrid::keep_rest_of`].
    pub(super) fn keep_rest_of(&mut self, old: &Self) {
        if let (Self::Grid(grid), Self::Grid(old)) = (self, old) {
            grid.keep_rest_of(old);
        }
    }

    /// Goes on from where the user is in `old`, as far as the same titles are there.
    pub(super) fn take_place_of(&mut self, old: &Self) {
        match (self, old) {
            (Self::Grid(grid), Self::Grid(old)) => grid.take_place_of(old),
            (Self::Shelves(shelves), Self::Shelves(old)) => shelves.take_place_of(old),
            (Self::Grid(_), Self::Shelves(_)) | (Self::Shelves(_), Self::Grid(_)) => {}
        }
    }

    /// Lets a page that failed be loaded again.
    pub(super) fn retry(&mut self) {
        match self {
            Self::Grid(grid) => grid.retry(),
            Self::Shelves(_) => {}
        }
    }

    /// Stops the page that is on its way.
    pub(super) fn cancel(&mut self) {
        match self {
            Self::Grid(grid) => grid.cancel(),
            Self::Shelves(_) => {}
        }
    }
}

impl Lifetime {
    pub(super) fn begin(age: Option<Duration>) -> Self {
        Self { since: SystemTime::now(), age: age.unwrap_or(DEFAULT_AGE) }
    }

    /// Goes by the clock on the wall, because the other one may stand still while a device sleeps. It is over too when
    /// that clock was set back.
    #[must_use]
    pub(super) fn is_over(self) -> bool {
        self.since.elapsed().map_or(true, |passed| passed >= self.age)
    }
}

impl SectionCall {
    /// A page after the first one.
    pub(super) async fn next_page(self, number: u32) -> Result<GridPage<SectionCard>, JobError> {
        let SectionPage { content, .. } = self.ask(number).await?;

        let SectionContent::Grid { cards, has_more } = content else {
            let reason = String::from("shelves after a page of a grid");
            return Err(CallError::WrongAnswer { what: "page of cards", reason }.into());
        };

        Ok(self.grid_page(cards, number, has_more))
    }

    async fn ask(&self, page: u32) -> Result<SectionPage, JobError> {
        let request = SectionRequest { page, filter: self.chosen.clone() };

        Ok(self.registry.load_section(&self.section, &request).await?)
    }

    /// The first `pages` pages, and the next one if `place` is not on these. The section is as old as the first one.
    async fn open(&self, pages: usize, place: Option<&TitleId>) -> Result<(Content, Lifetime), JobError> {
        let SectionPage { content, max_age } = self.ask(1).await?;
        let lifetime = Lifetime::begin(max_age);

        let (cards, has_more) = match content {
            SectionContent::Grid { cards, has_more } => (cards, has_more),
            SectionContent::Shelves(shelves) => {
                return Ok((Content::Shelves(Shelves::new(self.plugin(), shelves)), lifetime));
            }
        };

        let mut grid = PagedGrid::default();
        grid.apply_page(self.grid_page(cards, 1, has_more));

        while grid.has_more() && grid.page_count() < pages {
            grid.apply_page(self.clone().next_page(grid.next_page()).await?);
        }

        let has_place = place.is_none_or(|title| grid.items.iter().any(|card| card.id() == TitleRef::from(title)));
        if !has_place && grid.has_more() {
            grid.apply_page(self.clone().next_page(grid.next_page()).await?);
        }

        Ok((Content::Grid(Box::new(grid)), lifetime))
    }

    fn grid_page(&self, cards: Vec<Card>, number: u32, has_more: bool) -> GridPage<SectionCard> {
        let items = cards.into_iter().filter_map(|card| SectionCard::new(self.plugin(), card)).collect();
        let rest = if has_more { Rest::Promised } else { Rest::Nothing };

        GridPage { items, number, rest }
    }

    fn plugin(&self) -> &PluginId {
        &self.section.plugin
    }
}

impl Opening {
    /// Everything of it is made here, away from the thread that draws.
    pub(super) async fn run(self) -> Result<Opened, Infallible> {
        let Self { mut call, has_computed_filters, pages, place } = self;
        let mut filters = None;

        if has_computed_filters {
            let computed = match call.registry.section_filters(&call.section).await {
                Ok(computed) => SectionFilters::new(computed, &call.chosen),
                Err(error) => return Ok(Opened { filters: None, pages, shown: Err(error.into()) }),
            };

            call.chosen = computed.chosen();
            filters = Some(computed);
        }

        Ok(Opened { filters, pages, shown: call.open(pages, place.as_ref()).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_old_once_its_time_has_passed() {
        assert!(Lifetime::begin(Some(Duration::ZERO)).is_over());
        assert!(!Lifetime::begin(Some(Duration::from_hours(1))).is_over());
        assert!(!Lifetime::begin(None).is_over());
    }

    #[test]
    fn an_answer_is_old_after_the_clock_was_set_back() {
        let since = SystemTime::now() + Duration::from_hours(1);

        assert!(Lifetime { since, age: DEFAULT_AGE }.is_over());
    }
}
