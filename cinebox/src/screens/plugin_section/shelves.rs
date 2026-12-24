//! A section that is a page of shelves.

use cinebox_plugins::{CardShelf, PluginId};
use egui::{Id, Ui, UiBuilder};

use super::card::SectionCard;
use crate::app::nav::NavAction;
use crate::screens::shelf::{CardRow, section_shelf};
use crate::screens::tile::Tiled as _;
use crate::services::Services;
use crate::theme::Theme;
use crate::widgets::focus;
use crate::widgets::lazy_grid::{FocusedCell, Refocus};
use crate::widgets::lazy_rows::LazyRows;

/// Shelves always built at the start and at the end of the page, and to either side of the one with the focus. The focus
/// goes there from wherever the page was scrolled to, and with a held arrow on every frame, faster than the page follows.
const BUILT_BESIDE: usize = 2;

#[derive(Debug, Default)]
pub(super) struct Shelves {
    list: Vec<Shelf>,

    rows: LazyRows,

    /// The tile with the focus. Its shelf has to be built wherever it is.
    focused: Option<FocusedTile>,

    /// For the first frame in place of other shelves, when the tile with the focus is elsewhere than on those.
    moved: Option<MovedTile>,
}

#[derive(Debug, Clone, Copy)]
struct FocusedTile {
    shelf: usize,

    cell: FocusedCell,
}

#[derive(Debug, Clone, Copy)]
struct MovedTile {
    shelf: usize,

    refocus: Refocus,
}

#[derive(Debug)]
struct Shelf {
    /// No other shelf of the section has it.
    id: String,

    title: String,

    cards: Vec<SectionCard>,
}

impl Shelves {
    /// Leaves out shelves without cards.
    #[must_use]
    pub(super) fn new(plugin: &PluginId, shelves: Vec<CardShelf>) -> Self {
        let filled = shelves.into_iter().filter(|shelf| !shelf.cards.is_empty());

        let list = filled.map(|CardShelf { id, title, cards }| {
            let cards = cards.into_iter().filter_map(|card| SectionCard::new(plugin, card)).collect();

            Shelf { id, title, cards }
        });

        Self { list: list.collect(), ..Self::default() }
    }

    #[must_use]
    pub(super) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    #[must_use]
    pub(super) fn card_count(&self) -> usize {
        self.list.iter().map(|shelf| shelf.cards.len()).sum()
    }

    /// The title that has the focus in `old` keeps it, if it is on the same shelf still.
    pub(super) fn take_place_of(&mut self, old: &Self) {
        self.moved = self.find_focused(old);
    }

    /// Where the title that has the focus in `old` is here. `None` also when it is in the same place.
    fn find_focused(&self, old: &Self) -> Option<MovedTile> {
        let FocusedTile { shelf: before, cell: from } = old.focused?;
        let Shelf { id, cards, .. } = old.list.get(before)?;
        let focused = cards.get(from.index)?;

        let after = self.list.iter().position(|shelf| shelf.id == *id)?;
        let to = self.list[after].cards.iter().position(|card| card.id() == focused.id())?;
        let is_moved = (after, to) != (before, from.index);

        is_moved.then_some(MovedTile { shelf: after, refocus: Refocus { from, to } })
    }

    /// How far each shelf is scrolled is kept under `salt`.
    pub(super) fn ui(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme, salt: Id) -> Option<NavAction> {
        let Self { list, rows, focused, moved } = self;
        let moved = moved.take();
        let mut action = None;

        if moved.is_some() {
            focus::reveal_again(ui.ctx());
        }

        let ends = (0..BUILT_BESIDE).chain(list.len().saturating_sub(BUILT_BESIDE)..list.len());
        let kept = focused.take().map(|tile| tile.shelf);
        let around = kept.map_or(0..0, |shelf| shelf.saturating_sub(BUILT_BESIDE)..shelf + BUILT_BESIDE + 1);
        let keep = ends.chain(around);

        rows.show(ui, list.len(), keep, |ui, index| {
            let Shelf { id, title, cards } = &list[index];
            let row = CardRow { title, salt: "cards", items: cards };
            let refocus = moved.filter(|tile| tile.shelf == index).map(|tile| tile.refocus);

            let own_id = UiBuilder::new().id(salt.with(id));
            let shown = ui.scope_builder(own_id, |ui| section_shelf(ui, &row, refocus, svc, theme)).inner;

            if let Some(card) = shown.pressed {
                action = Some(card.open());
            }

            if let Some(cell) = shown.focused {
                *focused = Some(FocusedTile { shelf: index, cell });
            }
        });

        action
    }
}
