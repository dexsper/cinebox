//! A long grid or row of cells of one size that builds only those near the view, around the focus and, of a grid, at both
//! ends.
//!
//! The cells left out take up their space, and the ones after them keep the ids and places they have when every cell is
//! built.

use std::ops::Range;

use egui::emath::GuiRounding as _;
use egui::{Id, Rangef, Ui, Vec2, vec2};

/// How far past the view, in views, cells are still built.
const NEAR_SCREENS: f32 = 1.0;

/// Rows of a grid, or cells of a row, built on both sides of the one focused last, wherever it is. A held arrow can move
/// the focus on every frame, faster than the page follows, and each time it needs the next one to be there already.
const BUILT_AROUND_FOCUS: usize = 2;

/// Rows of a grid always built at its start and at its end. Focus that comes from outside, such as from a filter above a
/// grid that was scrolled away, goes to the very first or the very last, and a held arrow takes it on to the one after
/// that in the next frame. A row that scrolls sideways is only entered where it is in view.
const BUILT_AT_ENDS: usize = 2;

#[derive(Debug, Clone, Copy)]
pub(crate) struct LazyGrid {
    pub count: usize,

    pub cell: Vec2,

    pub gap: Vec2,

    /// Cells closer to the view than this are built even when the view is smaller than that. An infinite one builds all.
    pub margin: f32,

    /// For the first frame after the cells have changed places.
    pub refocus: Option<Refocus>,
}

/// A cell that has the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FocusedCell {
    pub index: usize,

    id: Id,
}

/// The focus goes from one cell to another, unless the user has moved it on already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refocus {
    pub from: FocusedCell,

    pub to: usize,
}

/// Which part of a grid the view is on.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Seen {
    /// The cells of all rows closer to the view than the margin of the grid.
    pub near: Range<usize>,

    /// The first cell of the first row that begins in view. `None` while the grid itself does.
    pub top: Option<usize>,

    pub focused: Option<FocusedCell>,

    columns: usize,

    row_pitch: f32,
}

/// Which cell of a grid was focused last. egui keeps it under `id`.
#[derive(Clone, Copy)]
struct FocusMemory {
    id: Id,
    focused: Option<Id>,
    last_cell: Option<usize>,

    /// The cell that takes the focus in this frame.
    refocus: Option<usize>,

    /// Built in this frame.
    focused_cell: Option<FocusedCell>,
}

impl Seen {
    /// The cell that the user is at: the one with the focus if it is in view, or else the first in view of a grid that
    /// begins above.
    #[must_use]
    pub(crate) fn place(&self) -> Option<usize> {
        let focused = self.focused.map(|cell| cell.index).filter(|cell| self.near.contains(cell));

        focused.or(self.top)
    }

    /// How much farther down the cell `to` is than the cell `from`.
    #[must_use]
    pub(crate) fn way_down(&self, from: usize, to: usize) -> f32 {
        #[expect(clippy::cast_precision_loss, reason = "a page is never so long that its rows do not fit `f32`")]
        let top_of = |cell: usize| (cell / self.columns.max(1)) as f32 * self.row_pitch;

        top_of(to) - top_of(from)
    }
}

impl FocusMemory {
    /// For a grid that leaves no cell out, so that none has to be kept for the focus.
    const UNUSED: Self = Self { id: Id::NULL, focused: None, last_cell: None, refocus: None, focused_cell: None };

    fn of(ui: &Ui, grid: &LazyGrid) -> Self {
        if grid.margin.is_infinite() {
            return Self::UNUSED;
        }

        let id = ui.unique_id().with("focused-cell");
        let memory = ui.memory(|memory| Self {
            id,
            focused: memory.focused(),
            last_cell: memory.data.get_temp(id),
            refocus: None,
            focused_cell: None,
        });

        memory.refocused(ui, grid)
    }

    fn refocused(self, ui: &Ui, grid: &LazyGrid) -> Self {
        let Some(Refocus { from, to }) = grid.refocus else { return self };

        if self.focused != Some(from.id) || to >= grid.count {
            return self;
        }

        // Or both cells would show the focus in this frame.
        ui.memory_mut(|memory| memory.surrender_focus(from.id));

        Self { focused: None, last_cell: Some(to), refocus: Some(to), ..self }
    }

    /// Before the cell `index`, the next widget of `ui`, is built.
    fn note(&mut self, ui: &Ui, index: usize) {
        let id = ui.next_auto_id();

        if self.refocus == Some(index) {
            self.focused = Some(id);
            ui.memory_mut(|memory| memory.request_focus(id));
        }

        if self.focused == Some(id) {
            self.focused_cell = Some(FocusedCell { index, id });
            ui.data_mut(|data| data.insert_temp(self.id, index));
        }
    }
}

impl LazyGrid {
    /// As many cells in a row as fit the width. `add` builds the cell at a position: one widget of the size of a cell,
    /// with an id of its own accord.
    pub(crate) fn wrapped(self, ui: &mut Ui, mut add: impl FnMut(&mut Ui, usize)) -> Seen {
        let grid = ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = self.gap;

            let columns = self.columns_that_fit(ui);
            let mut focus = FocusMemory::of(ui, &self);
            let seen = self.seen(ui, columns);
            let mut next = 0;

            for row in self.rows_to_build(ui, columns, focus) {
                self.leave_out_wrapped(ui, columns, next..row);
                next = row + 1;

                for index in self.cells(columns, row..next) {
                    focus.note(ui, index);
                    add(ui, index);
                }
            }

            self.leave_out_wrapped(ui, columns, next..self.rows(columns));

            Seen { focused: focus.focused_cell, ..seen }
        });

        grid.inner
    }

    /// Rows of exactly `columns` cells, so rounding never wraps one early. `add` is as in [`Self::wrapped`].
    pub(crate) fn in_columns(self, ui: &mut Ui, columns: u16, mut add: impl FnMut(&mut Ui, usize)) -> Seen {
        let columns = usize::from(columns);

        let grid = ui.scope(|ui| {
            ui.spacing_mut().item_spacing = self.gap;

            let mut focus = FocusMemory::of(ui, &self);
            let seen = self.seen(ui, columns);
            let mut next = 0;

            for row in self.rows_to_build(ui, columns, focus) {
                self.leave_out(ui, columns, next..row);
                next = row + 1;

                ui.horizontal(|ui| {
                    for index in self.cells(columns, row..next) {
                        focus.note(ui, index);
                        add(ui, index);
                    }
                });
            }

            self.leave_out(ui, columns, next..self.rows(columns));

            Seen { focused: focus.focused_cell, ..seen }
        });

        grid.inner
    }

    /// All cells side by side, for an area that scrolls sideways. `add` is as in [`Self::wrapped`]. Gives the focused
    /// cell.
    pub(crate) fn in_a_row(self, ui: &mut Ui, mut add: impl FnMut(&mut Ui, usize)) -> Option<FocusedCell> {
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = self.gap.x;

            let mut focus = FocusMemory::of(ui, &self);
            let mut next = 0;

            for index in self.cells_to_build(ui, focus) {
                self.leave_out_cells(ui, next..index);
                next = index + 1;

                focus.note(ui, index);
                add(ui, index);
            }

            self.leave_out_cells(ui, next..self.count);

            focus.focused_cell
        });

        row.inner
    }

    fn rows(&self, columns: usize) -> usize {
        self.count.div_ceil(columns)
    }

    fn cells(&self, columns: usize, rows: Range<usize>) -> Range<usize> {
        rows.start * columns..(rows.end * columns).min(self.count)
    }

    /// Counted the way egui wraps.
    fn columns_that_fit(&self, ui: &Ui) -> usize {
        let right = ui.max_rect().right();
        let mut left = ui.max_rect().left();
        let mut columns = 0;

        loop {
            left = rounded_end(left, self.cell.x) + self.gap.x;
            columns += 1;

            if columns >= self.count || right - left < self.cell.x {
                return columns;
            }
        }
    }

    /// Before any row is built.
    fn line_of_rows(&self, ui: &Ui, columns: usize) -> Line {
        let top = ui.cursor().top();

        Line { start: top, pitch: pitch(top, self.cell.y, self.gap.y), count: self.rows(columns) }
    }

    /// Without the focus.
    fn seen(&self, ui: &Ui, columns: usize) -> Seen {
        let rows = self.line_of_rows(ui, columns);
        let view = ui.clip_rect().y_range();
        let near = self.cells(columns, rows.near(view.expand(self.margin)));
        let top = rows.first_after(view.min).map(|row| row * columns);

        Seen { near, top, focused: None, columns, row_pitch: rows.pitch }
    }

    /// Ascending.
    fn rows_to_build(&self, ui: &Ui, columns: usize, focus: FocusMemory) -> impl Iterator<Item = usize> + use<> {
        let focused = focus.last_cell.map(|cell| cell / columns);

        self.line_of_rows(ui, columns).to_build(ui.clip_rect().y_range(), self.margin, focused, BUILT_AT_ENDS)
    }

    /// Of a single row, ascending.
    fn cells_to_build(&self, ui: &Ui, focus: FocusMemory) -> impl Iterator<Item = usize> + use<> {
        let left = ui.cursor().left();
        let line = Line { start: left, pitch: pitch(left, self.cell.x, self.gap.x), count: self.count };

        line.to_build(ui.clip_rect().x_range(), self.margin, focus.last_cell, 0)
    }

    #[expect(clippy::cast_precision_loss, reason = "a page is never so long that its rows do not fit `f32`")]
    fn size_of(&self, ui: &Ui, columns: usize, rows: usize) -> Vec2 {
        let left = ui.max_rect().left();
        let first_right = rounded_end(left, self.cell.x);
        let right = (1..columns).fold(first_right, |right, _| rounded_end(right + self.gap.x, self.cell.x));
        let height = rows as f32 * pitch(ui.cursor().top(), self.cell.y, self.gap.y) - self.gap.y;

        vec2(right - left.round_ui(), height)
    }

    fn leave_out(&self, ui: &mut Ui, columns: usize, rows: Range<usize>) {
        if rows.is_empty() {
            return;
        }

        ui.allocate_space(self.size_of(ui, columns, rows.len()));
        // The space took the id of the first row.
        ui.skip_ahead_auto_ids(rows.len() - 1);
    }

    fn leave_out_wrapped(&self, ui: &mut Ui, columns: usize, rows: Range<usize>) {
        if rows.is_empty() {
            return;
        }

        ui.allocate_space(self.size_of(ui, columns, rows.len()));
        // The space took the id of the first cell.
        ui.skip_ahead_auto_ids(self.cells(columns, rows).len() - 1);
        // The next row would be as high as the space otherwise.
        ui.end_row();
    }

    /// Cells of a single row.
    #[expect(clippy::cast_precision_loss, reason = "a row is never so long that its cells do not fit `f32`")]
    fn leave_out_cells(&self, ui: &mut Ui, cells: Range<usize>) {
        if cells.is_empty() {
            return;
        }

        let width = cells.len() as f32 * pitch(ui.cursor().left(), self.cell.x, self.gap.x) - self.gap.x;
        ui.allocate_space(vec2(width, self.cell.y));
        // The space took the id of the first cell.
        ui.skip_ahead_auto_ids(cells.len() - 1);
    }
}

/// Rows or cells one after another, `pitch` apart.
#[derive(Clone, Copy)]
struct Line {
    start: f32,
    pitch: f32,
    count: usize,
}

impl Line {
    /// Those near `view`, around the one that was `focused` last and as many as `ends` at either end, ascending.
    fn to_build(
        self,
        view: Rangef,
        margin: f32,
        focused: Option<usize>,
        ends: usize,
    ) -> impl Iterator<Item = usize> + use<> {
        let near = self.near(view.expand((view.span() * NEAR_SCREENS).max(margin)));
        let around = focused.map_or(0..0, |focused| {
            focused.saturating_sub(BUILT_AROUND_FOCUS)..(focused + BUILT_AROUND_FOCUS + 1).min(self.count)
        });
        let start = 0..ends.min(self.count);
        let end = self.count.saturating_sub(ends)..self.count;

        let mut parts = [start, near, around, end];
        parts.sort_unstable_by_key(|part| part.start);
        let mut next = 0;

        parts.into_iter().flat_map(move |part| {
            let rest = part.start.max(next)..part.end;
            next = next.max(part.end);

            rest
        })
    }

    /// The first one that begins at or after `position`. `None` when the line itself does.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "`position` is after the start of the line, and one far after it saturates to its last cell"
    )]
    fn first_after(self, position: f32) -> Option<usize> {
        if position <= self.start || self.count == 0 {
            return None;
        }

        let cell = ((position - self.start) / self.pitch).ceil() as usize;

        Some(cell.min(self.count - 1))
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a position before the line saturates to its first cell, one far after it to its last"
    )]
    fn near(self, view: Rangef) -> Range<usize> {
        let first = ((view.min - self.start) / self.pitch).floor() as usize;
        let end = ((view.max - self.start) / self.pitch).ceil() as usize;

        first.min(self.count)..end.min(self.count)
    }
}

/// From the start of a cell at `start` to the start of the next one. egui rounds halves away from zero, so a cell before
/// the origin may be one step of rounding shorter than one after it.
fn pitch(start: f32, length: f32, gap: f32) -> f32 {
    rounded_end(start, length) - start.round_ui() + gap
}

/// Where a side of a cell that begins at `start` ends. egui rounds both ends.
fn rounded_end(start: f32, length: f32) -> f32 {
    (start.round_ui() + length).round_ui()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Rect, Sense, UiBuilder, pos2};

    const VIEW: Rect = Rect { min: pos2(12.0, 64.0), max: pos2(412.0, 364.0) };
    const GAP: Vec2 = vec2(12.0, 4.0);

    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Cell {
        index: usize,
        id: Id,
        rect: Rect,
    }

    /// The cells that were built and the room that all of them take.
    struct Built {
        cells: Vec<Cell>,
        room: Rect,
    }

    fn grid(count: usize, cell: Vec2) -> LazyGrid {
        LazyGrid { count, cell, gap: GAP, margin: 0.0, refocus: None }
    }

    /// One frame of a page that begins at `top` and is seen through [`VIEW`].
    fn frame(ctx: &Context, top: f32, add_grid: impl Fn(&mut Ui, &mut dyn FnMut(&mut Ui, usize)), cell: Vec2) -> Built {
        let mut cells = Vec::new();
        let mut room = Rect::NOTHING;

        let mut output = ctx.run_ui(egui::RawInput::default(), |root| {
            cells.clear();
            let place = Rect::from_min_size(pos2(VIEW.left(), top), VIEW.size());

            root.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                ui.set_clip_rect(VIEW);
                add_grid(ui, &mut |cell_ui, index| {
                    let (rect, response) = cell_ui.allocate_exact_size(cell, Sense::click());
                    cells.push(Cell { index, id: response.id, rect });
                });
                room = ui.min_rect();
            });
        });
        output.textures_delta.clear();

        Built { cells, room }
    }

    fn lazy(ctx: &Context, top: f32, grid: LazyGrid, columns: Option<u16>) -> Built {
        seen(ctx, top, grid, columns).0
    }

    /// As [`lazy`], with what the grid says of it.
    fn seen(ctx: &Context, top: f32, grid: LazyGrid, columns: Option<u16>) -> (Built, Seen) {
        let seen = std::cell::RefCell::default();
        let add_grid = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui, usize)| {
            let now = match columns {
                Some(columns) => grid.in_columns(ui, columns, add),
                None => grid.wrapped(ui, add),
            };
            seen.replace(now);
        };

        (frame(ctx, top, add_grid, grid.cell), seen.take())
    }

    /// The same grid with every cell built.
    fn whole(top: f32, grid: LazyGrid, columns: Option<u16>) -> Built {
        let add_grid = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui, usize)| {
            let Some(columns) = columns.map(usize::from) else {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = grid.gap;
                    (0..grid.count).for_each(|index| add(ui, index));
                });
                return;
            };

            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = grid.gap;
                for first in (0..grid.count).step_by(columns) {
                    ui.horizontal(|ui| (first..grid.count.min(first + columns)).for_each(|index| add(ui, index)));
                }
            });
        };

        frame(&Context::default(), top, add_grid, grid.cell)
    }

    /// Grids on a wide screen and on a phone, at the top of the page and scrolled far down it. The last size makes egui
    /// round halves, which it does the other way above the origin.
    fn layouts() -> impl Iterator<Item = (f32, LazyGrid, Option<u16>)> {
        let tops = [64.0, -1_000.0, -9_000.37];
        let sizes = [vec2(119.7, 228.02), vec2(110.0, 60.0), vec2(119.7, 228.0 + 1.0 / 64.0)];

        tops.into_iter().flat_map(move |top| {
            let grids = sizes.into_iter().map(|size| grid(1_000, size));
            grids.flat_map(move |grid| [None, Some(3)].map(|columns| (top, grid, columns)))
        })
    }

    #[test]
    fn cells_keep_the_ids_and_places_of_a_whole_grid() {
        for (top, grid, columns) in layouts() {
            let lazy = lazy(&Context::default(), top, grid, columns);
            let whole = whole(top, grid, columns);

            for cell in lazy.cells {
                assert_eq!(cell, whole.cells[cell.index], "{columns:?} at {top}, {}", grid.cell);
            }
        }
    }

    #[test]
    fn rows_that_were_left_out_keep_their_room() {
        for (top, grid, columns) in layouts() {
            let lazy = lazy(&Context::default(), top, grid, columns);
            let whole = whole(top, grid, columns);

            assert_eq!(lazy.room, whole.room, "{columns:?} at {top}, {}", grid.cell);
        }
    }

    #[test]
    fn every_cell_in_view_is_built() {
        for (top, grid, columns) in layouts() {
            let lazy = lazy(&Context::default(), top, grid, columns);
            let whole = whole(top, grid, columns);

            let mut in_view = whole.cells.iter().filter(|cell| cell.rect.intersects(VIEW));
            assert!(in_view.all(|cell| lazy.cells.contains(cell)), "{columns:?} at {top}, {}", grid.cell);
        }
    }

    #[test]
    fn a_longer_list_builds_no_more_cells() {
        for columns in [None, Some(3)] {
            let built = |count| lazy(&Context::default(), -500.0, grid(count, vec2(110.0, 60.0)), columns).cells.len();

            assert_eq!(built(200), built(5_000));
        }
    }

    #[test]
    fn a_grid_without_cells_takes_no_room() {
        for columns in [None, Some(3)] {
            let lazy = lazy(&Context::default(), VIEW.top(), grid(0, vec2(110.0, 60.0)), columns);
            let whole = whole(VIEW.top(), grid(0, vec2(110.0, 60.0)), columns);

            assert_eq!(lazy.room, whole.room, "{columns:?}");
        }
    }

    #[test]
    fn a_cell_wider_than_the_grid_gets_a_row_of_its_own() {
        let wide = grid(3, vec2(VIEW.width() + 50.0, 60.0));

        let lazy = lazy(&Context::default(), VIEW.top(), wide, None);

        assert_eq!(lazy.cells, whole(VIEW.top(), wide, None).cells);
    }

    #[test]
    fn both_ends_are_built_wherever_the_view_is() {
        let grid = grid(1_000, vec2(110.0, 60.0));

        for columns in [None, Some(3)] {
            for top in [VIEW.top(), -9_000.0, -21_000.0] {
                let built = lazy(&Context::default(), top, grid, columns).cells;
                let is_built = |index: usize| built.iter().any(|cell| cell.index == index);

                assert!((0..6).chain(996..1_000).all(is_built), "{columns:?} at {top}");
            }
        }
    }

    #[test]
    fn a_cell_is_built_once() {
        for count in [1, 4, 7, 40] {
            let ctx = Context::default();
            let grid = grid(count, vec2(110.0, 60.0));
            let first_shown = lazy(&ctx, VIEW.top(), grid, Some(3));
            ctx.memory_mut(|memory| memory.request_focus(first_shown.cells[0].id));
            lazy(&ctx, VIEW.top(), grid, Some(3));

            let cells = lazy(&ctx, VIEW.top(), grid, Some(3)).cells;

            assert!(cells.is_sorted_by(|left, right| left.index < right.index), "{count}");
        }
    }

    #[test]
    fn rows_around_the_focus_stay_built_out_of_view() {
        let grid = grid(1_000, vec2(110.0, 60.0));

        for columns in [None, Some(3)] {
            let ctx = Context::default();
            let first_shown = lazy(&ctx, VIEW.top(), grid, columns);
            ctx.memory_mut(|memory| memory.request_focus(first_shown.cells[7].id));
            lazy(&ctx, VIEW.top(), grid, columns);

            let scrolled = lazy(&ctx, -9_000.0, grid, columns);

            // The third row was focused: two rows above it, itself and two below.
            let far_above = scrolled.cells.iter().filter(|cell| cell.rect.bottom() < -1_000.0);
            assert!(far_above.map(|cell| cell.index).eq(0..15), "{columns:?}");
        }
    }

    #[test]
    fn a_grid_knows_what_of_it_is_in_view() {
        let grid = LazyGrid { margin: 100.0, ..grid(1_000, vec2(110.0, 60.0)) };
        let is_in_view = |cell: &Cell, margin: f32| cell.rect.y_range().intersects(VIEW.y_range().expand(margin));

        for columns in [None, Some(3)] {
            let (built, seen) = seen(&Context::default(), -9_000.0, grid, columns);

            let in_view = built.cells.iter().filter(|cell| cell.rect.top() >= VIEW.top());
            assert_eq!(seen.top, in_view.map(|cell| cell.index).min(), "{columns:?}");
            let near = built.cells.iter().filter(|cell| is_in_view(cell, 100.0)).map(|cell| cell.index);
            assert!(near.eq(seen.near), "{columns:?}");
        }
    }

    #[test]
    fn a_grid_that_begins_in_view_has_nothing_above_it() {
        let (_, seen) = seen(&Context::default(), VIEW.top(), grid(1_000, vec2(110.0, 60.0)), None);

        assert_eq!(seen.top, None);
        assert_eq!(seen.near.start, 0);
    }

    #[test]
    fn the_focus_goes_with_a_cell_that_has_moved() {
        for (columns, to) in [None, Some(3)].into_iter().flat_map(|columns| [(columns, 2), (columns, 700)]) {
            let ctx = Context::default();
            let grid = grid(1_000, vec2(110.0, 60.0));
            let first_shown = lazy(&ctx, VIEW.top(), grid, columns);
            ctx.memory_mut(|memory| memory.request_focus(first_shown.cells[7].id));
            let from = seen(&ctx, VIEW.top(), grid, columns).1.focused.unwrap();
            assert_eq!(from.index, 7);

            let moved = LazyGrid { refocus: Some(Refocus { from, to }), ..grid };
            let (built, seen) = seen(&ctx, VIEW.top(), moved, columns);

            assert_eq!(seen.focused.map(|cell| cell.index), Some(to), "{columns:?}");
            let has_focus = |cell: &&Cell| ctx.memory(|memory| memory.has_focus(cell.id));
            assert_eq!(built.cells.iter().find(has_focus).map(|cell| cell.index), Some(to), "{columns:?}");
        }
    }

    #[test]
    fn a_focus_that_the_user_has_moved_on_stays_there() {
        let ctx = Context::default();
        let grid = grid(1_000, vec2(110.0, 60.0));
        let first_shown = lazy(&ctx, VIEW.top(), grid, None);
        ctx.memory_mut(|memory| memory.request_focus(first_shown.cells[7].id));
        let from = seen(&ctx, VIEW.top(), grid, None).1.focused.unwrap();
        ctx.memory_mut(|memory| memory.request_focus(first_shown.cells[8].id));

        let moved = LazyGrid { refocus: Some(Refocus { from, to: 2 }), ..grid };
        let (_, seen) = seen(&ctx, VIEW.top(), moved, None);

        assert_eq!(seen.focused.map(|cell| cell.index), Some(8));
    }

    mod in_a_row {
        use super::*;

        const CELL: Vec2 = vec2(119.7, 228.02);

        /// One frame of a row that begins at `left` and is seen through [`VIEW`].
        fn frame(ctx: &Context, left: f32, add_row: impl Fn(&mut Ui, &mut dyn FnMut(&mut Ui, usize))) -> Built {
            let mut cells = Vec::new();
            let mut room = Rect::NOTHING;

            let mut output = ctx.run_ui(egui::RawInput::default(), |root| {
                cells.clear();
                let place = Rect::from_min_size(pos2(left, VIEW.top()), vec2(f32::INFINITY, VIEW.height()));

                root.scope_builder(UiBuilder::new().max_rect(place), |ui| {
                    ui.set_clip_rect(VIEW);
                    add_row(ui, &mut |cell_ui, index| {
                        let (rect, response) = cell_ui.allocate_exact_size(CELL, Sense::click());
                        cells.push(Cell { index, id: response.id, rect });
                    });
                    room = ui.min_rect();
                });
            });
            output.textures_delta.clear();

            Built { cells, room }
        }

        fn lazy(ctx: &Context, left: f32, count: usize) -> Built {
            let add_row = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui, usize)| {
                let _focused = grid(count, CELL).in_a_row(ui, add);
            };

            frame(ctx, left, add_row)
        }

        /// The same row with every cell built.
        fn whole(left: f32, count: usize) -> Built {
            let add_row = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui, usize)| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP.x;
                    (0..count).for_each(|index| add(ui, index));
                });
            };

            frame(&Context::default(), left, add_row)
        }

        #[test]
        fn cells_keep_the_ids_and_places_of_a_whole_row() {
            for left in [12.0, -700.0, -9_000.37] {
                let lazy = lazy(&Context::default(), left, 100);
                let whole = whole(left, 100);

                let is_same = |cell: &Cell| *cell == whole.cells[cell.index];
                assert!(lazy.cells.iter().all(is_same), "at {left}");
                assert_eq!(lazy.room, whole.room, "at {left}");

                let mut in_view = whole.cells.iter().filter(|cell| cell.rect.intersects(VIEW));
                assert!(in_view.all(|cell| lazy.cells.contains(cell)), "at {left}");
            }
        }

        #[test]
        fn a_longer_row_builds_no_more_cells() {
            let built = |count| lazy(&Context::default(), -500.0, count).cells.len();

            assert_eq!(built(50), built(5_000));
        }

        #[test]
        fn cells_around_the_focus_stay_built_out_of_view() {
            let ctx = Context::default();
            let first_shown = lazy(&ctx, VIEW.left(), 100);
            ctx.memory_mut(|memory| memory.request_focus(first_shown.cells[3].id));
            lazy(&ctx, VIEW.left(), 100);

            let scrolled = lazy(&ctx, -9_000.0, 100);

            let far_left = scrolled.cells.iter().filter(|cell| cell.rect.right() < -5_000.0);
            assert!(far_left.map(|cell| cell.index).eq(1..6));
        }
    }
}
