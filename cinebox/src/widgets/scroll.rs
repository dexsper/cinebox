//! Overlay scrollbars, click-drag, Shift+wheel, and inertial coasting.
//!
//! A wheel notch becomes velocity; friction is exponential. Drag stays with
//! egui so nested buttons still receive clicks.

use egui::containers::scroll_area::{DragScroll, ScrollBarVisibility, ScrollSource};
use egui::{
    Align, AsIdSalt, Context, Direction, Event, Id, Margin, Modifiers, MouseWheelUnit, Pos2, Rect, Response,
    ScrollArea, Shape, Ui, UiKind, Vec2, Vec2b, pos2, vec2,
};

use crate::platform;

const FRICTION: f32 = 4.2;
const MIN_SPEED: f32 = 22.0;
const WHEEL_GAIN: f32 = 10.0;
const PIXEL_GAIN: f32 = 6.0;
const MAX_SPEED: f32 = 4200.0;
const WHEEL_TAKEN: &str = "cinebox-wheel-taken";
const REVEALED: &str = "cinebox-scroll-revealed";
const BUILDING: &str = "cinebox-scroll-building";
const GLIDE_TOP: &str = "cinebox-scroll-glide-top";
const BOTTOM_FADE_SIZE: f32 = 56.0;
const BOTTOM_FADE_STRENGTH: f32 = 0.72;
const BOTTOM_FADE_BANDS: u8 = 12;

/// Gutter kept clear on the scrollbar side so the floating bar never sits on top of content.
pub(crate) const SCROLL_GUTTER: i8 = 10;

const EDGE_EPS: f32 = 0.5;
/// How far a finger on a shelf travels before its drag picks an axis.
const AXIS_SLOP: f32 = 8.0;
/// egui's id suffix of the drag-to-scroll area inside a `ScrollArea`.
const DRAG_AREA: &str = "area";

#[derive(Clone, Copy, Debug)]
struct Coast {
    vel: Vec2,
    offset: Vec2,
    rect: Rect,
    /// What the area shows of its content, on screen.
    view: Rect,
    vertical: bool,
    /// On its way to the top after [`reveal_page_top`].
    gliding: bool,
    /// How far down the content was laid out. While egui animates a scroll,
    /// `offset` is already a frame ahead of it.
    shown_y: f32,
    dragging: bool,
    max_offset: Vec2,
    /// How tall the area came out last frame.
    height: f32,
    /// The egui `ScrollArea` this coast drives.
    area: Id,
    shelf_drag: ShelfDrag,
    /// Where the heading of a shelf made with [`headed`] began last frame.
    heading_top: Option<f32>,
    /// The last pass it moved in or was asked to scroll in: see [`is_settled`].
    stirred_in: Option<u64>,
}

/// Whether the finger dragging a shelf has picked an axis yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShelfDrag {
    Undecided,
    /// The finger moved sideways, so the drag is the shelf's own.
    Sideways,
}

impl Default for Coast {
    fn default() -> Self {
        Self {
            vel: Vec2::ZERO,
            offset: Vec2::ZERO,
            rect: Rect::NOTHING,
            view: Rect::NOTHING,
            vertical: false,
            gliding: false,
            shown_y: 0.0,
            dragging: false,
            max_offset: Vec2::splat(f32::INFINITY),
            height: 0.0,
            area: Id::NULL,
            shelf_drag: ShelfDrag::Undecided,
            heading_top: None,
            stirred_in: None,
        }
    }
}

impl Coast {
    fn impulse(&mut self, dvel: Vec2, enabled: Vec2b) {
        for d in 0..2 {
            if !enabled[d] || dvel[d] == 0.0 {
                continue;
            }
            if self.blocked(d, dvel[d]) {
                continue;
            }
            self.vel[d] = (self.vel[d] + dvel[d]).clamp(-MAX_SPEED, MAX_SPEED);
        }
    }

    fn blocked(&self, axis: usize, vel: f32) -> bool {
        let max = self.max_offset[axis].max(0.0);
        (vel < 0.0 && self.offset[axis] <= EDGE_EPS) || (vel > 0.0 && self.offset[axis] >= max - EDGE_EPS)
    }

    fn stop(&mut self) {
        self.vel = Vec2::ZERO;
    }

    fn begin_at(&mut self, start: Start) {
        match start {
            Start::Kept => {}
            Start::Top => {
                self.offset = Vec2::ZERO;
                self.stop();
            }
            Start::Shifted(down) => self.offset.y = (self.offset.y + down).max(0.0),
        }
    }

    fn moving(&self) -> bool {
        self.vel.x.abs().max(self.vel.y.abs()) >= MIN_SPEED
    }

    fn step(&mut self, dt: f32) -> Vec2 {
        let dt = dt.clamp(0.001, 0.05);
        let moved = self.vel * dt;
        self.vel *= (-FRICTION * dt).exp();
        if self.vel.x.abs() < MIN_SPEED {
            self.vel.x = 0.0;
        }
        if self.vel.y.abs() < MIN_SPEED {
            self.vel.y = 0.0;
        }
        moved
    }

    /// Keep offset inside the content and kill velocity into a wall.
    fn clamp_edges(&mut self, enabled: Vec2b) {
        for d in 0..2 {
            if !enabled[d] {
                continue;
            }
            let max = self.max_offset[d].max(0.0);
            if self.offset[d] <= EDGE_EPS {
                self.offset[d] = 0.0;
                if self.vel[d] < 0.0 {
                    self.vel[d] = 0.0;
                }
            }
            if self.offset[d] >= max - EDGE_EPS {
                self.offset[d] = max;
                if self.vel[d] > 0.0 {
                    self.vel[d] = 0.0;
                }
            }
        }
    }
}

/// Keeps rows away from the floating scrollbar's edge without shrinking the hit area.
fn gutter_margin(enabled: Vec2b) -> Margin {
    Margin {
        right: if enabled[1] { SCROLL_GUTTER } else { 0 },
        bottom: if enabled[0] { SCROLL_GUTTER } else { 0 },
        ..Margin::ZERO
    }
}

fn source(drag: DragScroll) -> ScrollSource {
    ScrollSource { scroll_bar: true, drag, mouse_wheel: false }
}

/// Where a page is in this frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) enum Start {
    /// Where it was in the last one.
    #[default]
    Kept,

    /// At the top (new title, re-entry).
    Top,

    /// So far below where it was in the last one, because its content has moved down by that much.
    Shifted(f32),
}

#[derive(Debug, Clone, Copy)]
struct AreaOptions {
    enabled: Vec2b,
    auto_shrink: Vec2b,
    max_height: Option<f32>,
    start: Start,
    /// A shelf's heading: the page brings it into view along with the shelf's focused widget.
    heading_top: Option<f32>,
}

impl AreaOptions {
    const fn vertical() -> Self {
        Self {
            enabled: Vec2b { x: false, y: true },
            auto_shrink: Vec2b::FALSE,
            max_height: None,
            start: Start::Kept,
            heading_top: None,
        }
    }

    const fn horizontal(heading_top: Option<f32>) -> Self {
        Self {
            enabled: Vec2b { x: true, y: false },
            auto_shrink: Vec2b { x: false, y: true },
            max_height: None,
            start: Start::Kept,
            heading_top,
        }
    }
}

/// Vertical page scroll with overlay bar, drag, and inertia.
pub(crate) fn vertical(ui: &mut Ui, id: impl AsIdSalt, add: impl FnOnce(&mut Ui)) {
    show(ui, id, AreaOptions::vertical(), add);
}

/// Like [`vertical`], but with `is_reset` this frame starts at the top (new title, re-entry).
pub(crate) fn page(ui: &mut Ui, id: impl AsIdSalt, is_reset: bool, add: impl FnOnce(&mut Ui)) {
    let start = if is_reset { Start::Top } else { Start::Kept };

    page_at(ui, id, start, add);
}

/// Like [`vertical`], but this frame may start elsewhere than the last one ended.
pub(crate) fn page_at(ui: &mut Ui, id: impl AsIdSalt, start: Start, add: impl FnOnce(&mut Ui)) {
    show(ui, id, AreaOptions { start, ..AreaOptions::vertical() }, add);
}

/// Like [`vertical`], but capped: grows with content up to `max_height` (popups).
pub(crate) fn vertical_capped(ui: &mut Ui, id: impl AsIdSalt, max_height: f32, add: impl FnOnce(&mut Ui)) {
    let auto_shrink = Vec2b::new(false, true);
    let options = AreaOptions { auto_shrink, max_height: Some(max_height), ..AreaOptions::vertical() };

    show(ui, id, options, add);
}

/// What a scroll area showed when it was last built.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AreaShape {
    /// The part of its content on screen.
    pub(crate) view: Rect,
    pub(crate) is_vertical: bool,
    /// Where the heading of a shelf made with [`headed`] begins.
    pub(crate) heading_top: Option<f32>,
}

impl AreaShape {
    /// Along the axis the area scrolls: across it egui may clip `view` to an
    /// area around it, which already decides what is shown there.
    fn scrolled(self, rect: Rect) -> (egui::Rangef, egui::Rangef) {
        if self.is_vertical {
            return (self.view.y_range(), rect.y_range());
        }

        (self.view.x_range(), rect.x_range())
    }

    /// Some of `rect` is in view.
    #[must_use]
    pub(crate) fn shows_part(self, rect: Rect) -> bool {
        let (view, span) = self.scrolled(rect);

        view.intersection(span).span() > 0.0
    }

    /// All of `rect` is in view, give or take `slack`.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn shows_all(self, rect: Rect, slack: f32) -> bool {
        let (view, span) = self.scrolled(rect);

        view.min - slack <= span.min && span.max <= view.max + slack
    }
}

/// `area` as [`enclosing`] names it.
#[must_use]
pub(crate) fn shape(ctx: &Context, area: Id) -> AreaShape {
    let coast = coast_of(ctx, area);

    AreaShape { view: coast.view, is_vertical: coast.vertical, heading_top: coast.heading_top }
}

/// The scroll areas whose content is being built right now, outermost first.
#[must_use]
pub(crate) fn enclosing(ctx: &Context) -> Vec<Id> {
    let building = ctx.data(|d| d.get_temp::<Vec<Id>>(Id::new(BUILDING)));
    building.unwrap_or_default()
}

/// Builds an area's content with the area on the stack [`enclosing`] reads.
fn inside_area<R>(ctx: &Context, area: Id, build: impl FnOnce() -> R) -> R {
    let key = Id::new(BUILDING);
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Id>>(key).push(area));
    let result = build();
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Id>>(key).pop());

    result
}

/// Builds a popup, which floats over the areas it is opened from: it is in none of them, and what is scrolled into
/// view inside it moves none of them.
pub(crate) fn afloat<R>(ctx: &Context, build: impl FnOnce() -> R) -> R {
    let [building, revealed] = [Id::new(BUILDING), Id::new(REVEALED)];
    let (areas, last_revealed) = ctx.data_mut(|d| {
        let areas = std::mem::take(d.get_temp_mut_or_default::<Vec<Id>>(building));

        (areas, d.get_temp::<(u64, Rect)>(revealed))
    });

    let result = build();

    ctx.data_mut(|d| {
        d.insert_temp(building, areas);
        d.remove::<(u64, Rect)>(revealed);

        if let Some(last_revealed) = last_revealed {
            d.insert_temp(revealed, last_revealed);
        }
    });

    result
}

/// Scroll every area around the widget until it is in view.
pub(crate) fn reveal(response: &Response) {
    response.scroll_to_me(None);

    let ctx = &response.ctx;
    let revealed = (ctx.cumulative_pass_nr(), response.rect);
    ctx.data_mut(|d| d.insert_temp(Id::new(REVEALED), revealed));
}

/// The innermost of `areas` (outermost first, as [`enclosing`] gives them)
/// that scrolls up and down.
#[must_use]
pub(crate) fn innermost_page(ctx: &Context, areas: &[Id]) -> Option<Id> {
    let coasts = areas.iter().rev().map(|area| (*area, coast_of(ctx, *area)));
    let mut pages = coasts.filter(|(_, coast)| coast.vertical);

    pages.next().map(|(area, _)| area)
}

/// `page` is scrolled down, and at its top `rect` (a widget in it) would still be in view.
#[must_use]
pub(crate) fn can_show_top(ctx: &Context, page: Id, rect: Rect) -> bool {
    let coast = coast_of(ctx, page);
    if coast.offset.y <= EDGE_EPS {
        return false;
    }

    let content_top = coast.view.top() - coast.offset.y;
    rect.bottom() - content_top <= coast.view.height()
}

/// Like [`reveal`], but `page`, an area around the widget, scrolls to its very
/// top instead of just far enough. A shelf around the widget still scrolls it
/// into view sideways.
pub(crate) fn reveal_page_top(response: &Response, page: Id) {
    let ctx = &response.ctx;
    // Apart from the area's own state, which it writes back when it is done.
    ctx.data_mut(|d| d.insert_temp(page.with(GLIDE_TOP), true));
    ctx.request_repaint();

    // Not recorded as revealed: the page would scroll to the widget as well.
    let in_page_itself = enclosing(ctx).last() == Some(&page);
    if !in_page_itself {
        response.scroll_to_me(None);
    }
}

/// None of `areas` (as [`enclosing`] gives them) is still scrolling. egui lays
/// an area out at last frame's offset before it moves the offset on, so a
/// scroll asked for while one is under way lands past its target by that
/// move: a held arrow ran Home's posters up under the header.
#[must_use]
pub(crate) fn is_settled(ctx: &Context, areas: &[Id]) -> bool {
    let now = ctx.cumulative_pass_nr();
    let is_still = |area: &Id| coast_of(ctx, *area).stirred_in.is_none_or(|pass| pass.saturating_add(1) < now);

    areas.iter().all(is_still)
}

/// How far a widget in `areas` (as [`enclosing`] gives them) has yet to move
/// while a page around it glides to its top.
#[must_use]
pub(crate) fn glide_left(ctx: &Context, areas: &[Id]) -> Vec2 {
    let gliding = areas.iter().filter(|area| glides(ctx, **area));
    let left: f32 = gliding.map(|area| coast_of(ctx, *area).shown_y).sum();

    vec2(0.0, left)
}

/// Also before the page has picked up the request: the D-pad can come first.
fn glides(ctx: &Context, area: Id) -> bool {
    let requested = ctx.data(|d| d.get_temp::<bool>(area.with(GLIDE_TOP)));
    if requested.is_some() {
        return true;
    }

    coast_of(ctx, area).gliding
}

fn coast_of(ctx: &Context, area: Id) -> Coast {
    ctx.data(|d| d.get_temp(area)).unwrap_or_default()
}

fn revealed_this_pass(ctx: &Context) -> Option<Rect> {
    let (pass, rect) = ctx.data(|d| d.get_temp::<(u64, Rect)>(Id::new(REVEALED)))?;

    (pass == ctx.cumulative_pass_nr()).then_some(rect)
}

/// egui hands a scroll target to the innermost area only, and that area drops
/// the axis it does not scroll: a shelf would move sideways while the page
/// around it stays put. Passes that axis on to the enclosing area, stretched
/// up to the shelf's heading so that scrolling up does not cut it off.
fn pass_reveal_out(ui: &Ui, enabled: Vec2b, heading_top: Option<f32>) {
    if enabled.all() {
        return;
    }

    if !ui.stack().contained_in(UiKind::ScrollArea) {
        return;
    }

    let Some(mut rect) = revealed_this_pass(ui.ctx()) else { return };

    if let Some(top) = heading_top {
        rect.min.y = rect.min.y.min(top);
    }

    ui.scroll_to_rect(rect, None);
}

/// Horizontal shelf: height follows content.
pub(crate) fn horizontal<R>(ui: &mut Ui, id: impl AsIdSalt, add: impl FnOnce(&mut Ui) -> R) -> R {
    show(ui, id, AreaOptions::horizontal(None), add)
}

/// Like [`horizontal`], under a heading that starts at `heading_top`: when the
/// D-pad moves into the shelf, the page scrolls far enough to show the heading too.
pub(crate) fn headed(ui: &mut Ui, id: impl AsIdSalt, heading_top: f32, add: impl FnOnce(&mut Ui)) {
    show(ui, id, AreaOptions::horizontal(Some(heading_top)), add);
}

fn show<R>(ui: &mut Ui, salt: impl AsIdSalt, options: AreaOptions, add: impl FnOnce(&mut Ui) -> R) -> R {
    let AreaOptions { enabled, auto_shrink, max_height, start, heading_top } = options;
    let coast_id = ui.id().with(("coast", &salt));
    let mut coast: Coast = ui.ctx().data(|d| d.get_temp(coast_id)).unwrap_or_default();
    let last_offset = coast.offset;

    coast.begin_at(start);

    let glide_top = ui.ctx().data_mut(|d| d.remove_temp::<bool>(coast_id.with(GLIDE_TOP)));
    let glide_top = glide_top.unwrap_or(false);
    if glide_top {
        coast.stop();
    }

    let pointer_down = ui.input(|i| i.pointer.primary_down());
    if coast.dragging || (pointer_down && pointer_over(ui, coast.rect)) {
        coast.stop();
    }

    let coasting = coast.moving();
    if coasting && !pointer_down {
        let dt = ui.input(|i| i.stable_dt);
        let delta = coast.step(dt);
        coast.offset += delta;
        coast.clamp_edges(enabled);
    }

    let is_touch_shelf = !enabled[1] && platform::profile(ui.ctx()).is_handheld();
    let drag = if is_touch_shelf { shelf_drag(ui.ctx(), &mut coast) } else { DragScroll::Always };

    let origin = ui.cursor().min;
    let mut area = ScrollArea::new(enabled)
        .id_salt(salt)
        .auto_shrink(auto_shrink)
        .scroll_source(source(drag))
        .scroll_bar_visibility(bar_visibility(ui, enabled, origin, coast.height))
        .content_margin(gutter_margin(enabled));

    if let Some(height) = max_height {
        area = area.max_height(height);
    }

    // Otherwise it is left to egui.
    let is_forced = coasting || start != Start::Kept;
    if is_forced && enabled[0] {
        area = area.horizontal_scroll_offset(coast.offset.x);
    }
    if is_forced && enabled[1] {
        area = area.vertical_scroll_offset(coast.offset.y);
    }

    let revealed_outside = revealed_this_pass(ui.ctx()).is_some();
    let ctx = ui.ctx().clone();
    let output = inside_area(&ctx, coast_id, || {
        area.show(ui, |ui| {
            let added = add(ui);
            if glide_top {
                scroll_to_content_top(ui);
            }
            (ui.min_rect().top(), added)
        })
    });

    let (content_top, added) = output.inner;
    let revealed_inside = !revealed_outside && revealed_this_pass(ui.ctx()).is_some();
    if !revealed_outside {
        pass_reveal_out(ui, enabled, heading_top);
    }

    let band = Band {
        origin,
        bottom: ui.cursor().min.y - ui.spacing().item_spacing.y,
        inner: output.inner_rect,
        content: output.content_size,
    };
    let hit = hover_rect(&band, enabled, ui.clip_rect());

    if enabled[1] {
        paint_bottom_fade(ui, output.inner_rect, output.content_size, output.state.offset);
    }

    let hovered = pointer_over(ui, hit);
    let dragging = is_scroll_dragging(ui, output.id);

    if dragging {
        coast.stop();
    } else if !pointer_down && hovered {
        apply_wheel(ui, enabled, &mut coast);
    }

    coast.dragging = dragging;
    coast.area = output.id;
    coast.rect = hit;
    coast.view = output.inner_rect;
    coast.vertical = enabled[1];
    coast.heading_top = heading_top;
    let has_moved = (output.state.offset - last_offset).length_sq() > 0.0;
    if has_moved || revealed_inside || glide_top {
        coast.stirred_in = Some(ui.ctx().cumulative_pass_nr());
    }

    coast.offset = output.state.offset;
    coast.shown_y = output.inner_rect.top() - content_top;
    coast.height = ui.cursor().min.y - ui.spacing().item_spacing.y - origin.y;
    coast.max_offset = vec2(
        (output.content_size.x - output.inner_rect.width()).max(0.0),
        (output.content_size.y - output.inner_rect.height()).max(0.0),
    );

    coast.clamp_edges(enabled);
    let gliding = glide_top || coast.gliding;
    coast.gliding = gliding && glides_on(&coast, revealed_inside);
    if coast.moving() {
        ui.ctx().request_repaint();
    }

    ui.ctx().data_mut(|d| d.insert_temp(coast_id, coast));

    added
}

/// egui pulls a nested area's bar up into view when the area ends below the
/// page's viewport; a shelf there hides its bar instead.
fn bar_visibility(ui: &Ui, enabled: Vec2b, origin: Pos2, height: f32) -> ScrollBarVisibility {
    let below_view = origin.y + height > ui.clip_rect().bottom() + EDGE_EPS;
    if !enabled[1] && below_view {
        return ScrollBarVisibility::AlwaysHidden;
    }

    ScrollBarVisibility::VisibleWhenNeeded
}

/// A glide to the top lasts until the page gets there, unless something else
/// takes over its scrolling.
fn glides_on(coast: &Coast, revealed_inside: bool) -> bool {
    if revealed_inside {
        return false;
    }

    if coast.dragging || coast.moving() {
        return false;
    }

    coast.shown_y > EDGE_EPS
}

/// Animated like egui's own reveals. Called after the content, so no area
/// nested in it takes the target first.
fn scroll_to_content_top(ui: &Ui) {
    // egui lands an `Align::TOP` target one item spacing above the rect.
    let top = ui.min_rect().top() + ui.spacing().item_spacing.y;
    let rect = Rect::from_x_y_ranges(ui.min_rect().x_range(), top..=top);

    ui.scroll_to_rect(rect, Some(Align::TOP));
}

fn paint_bottom_fade(ui: &Ui, inner: Rect, content: Vec2, offset: Vec2) {
    let overflow = content.y - inner.height();
    let distance = overflow - offset.y;
    if distance <= 0.0 {
        return;
    }

    let peak = (distance / BOTTOM_FADE_SIZE).clamp(0.0, 1.0) * BOTTOM_FADE_STRENGTH;
    let bg = ui.visuals().panel_fill;
    let fade = Rect::from_min_max(pos2(inner.left(), inner.bottom() - BOTTOM_FADE_SIZE), inner.right_bottom());

    let bands = f32::from(BOTTOM_FADE_BANDS);

    for i in 0..BOTTOM_FADE_BANDS {
        let a0 = f32::from(i) / bands;
        let a1 = f32::from(i + 1) / bands;
        let c0 = bg.gamma_multiply(peak * a0 * a0);
        let c1 = bg.gamma_multiply(peak * a1 * a1);
        let y0 = fade.top() + fade.height() * a0;
        let y1 = fade.top() + fade.height() * a1;
        let band = Rect::from_min_max(pos2(fade.left(), y0), pos2(fade.right(), y1));

        ui.painter().add(Shape::gradient_rect(band, Direction::TopDown, [c0, c1]));
    }
}

/// Where a scroll area was laid out in its parent.
#[derive(Debug, Clone, Copy)]
struct Band {
    origin: Pos2,
    /// The parent's cursor after the area, less the item spacing.
    bottom: f32,
    inner: Rect,
    content: Vec2,
}

/// Visible hover target from the parent layout band, not `inner_rect`.
///
/// Nested `ScrollArea::inner_rect` can follow a clipped `available_rect` after
/// the parent has scrolled, so the first shelves keep covering the viewport.
fn hover_rect(band: &Band, enabled: Vec2b, clip: Rect) -> Rect {
    let Band { origin, bottom, inner, content } = *band;
    // Do not min() with inner.size(): after the parent scrolls, inner_rect can be
    // the clipped viewport, so the first shelves would keep covering it.
    let mut bottom_right = pos2(origin.x + inner.width(), bottom);
    if !enabled[0] {
        bottom_right.x = origin.x + content.x.min(inner.width().max(1.0));
    }

    if !enabled[1] {
        bottom_right.y = origin.y + content.y;
    }

    if bottom_right.y < origin.y {
        bottom_right.y = origin.y;
    }

    Rect::from_min_max(origin, bottom_right).intersect(clip)
}

fn pointer_over(ui: &Ui, rect: Rect) -> bool {
    rect.is_positive() && ui.rect_contains_pointer(rect)
}

/// Viewport on scroll axes; content size on the rest so a shelf cannot cover rows below it.
#[cfg(test)]
fn hit_rect(inner: Rect, content: Vec2, enabled: Vec2b) -> Rect {
    let mut size = inner.size();
    if !enabled[0] {
        size.x = content.x.min(size.x);
    }
    if !enabled[1] {
        size.y = content.y.min(size.y);
    }
    Rect::from_min_size(inner.min, size)
}

/// A finger never moves straight, and egui gives the drag to the shelf under
/// it on touch-down. So the shelf holds still until the finger has gone
/// [`AXIS_SLOP`], keeps a mostly sideways drag, and hands the rest to the page
/// around it. [`DragScroll::Never`] while the shelf must not move.
fn shelf_drag(ctx: &Context, coast: &mut Coast) -> DragScroll {
    if !ctx.is_being_dragged(coast.area.with(DRAG_AREA)) {
        coast.shelf_drag = ShelfDrag::Undecided;
        return DragScroll::Always;
    }

    if coast.shelf_drag == ShelfDrag::Sideways {
        return DragScroll::Always;
    }

    let travel = ctx.input(|i| Some(i.pointer.latest_pos()? - i.pointer.press_origin()?));
    let Some(travel) = travel.filter(|travel| travel.length() >= AXIS_SLOP) else { return DragScroll::Never };

    if travel.x.abs() >= travel.y.abs() {
        coast.shelf_drag = ShelfDrag::Sideways;
        return DragScroll::Always;
    }

    hand_drag_to_page(ctx);

    DragScroll::Never
}

/// Moves the current drag to the innermost page around the area being built,
/// or ends it when no page there can scroll.
fn hand_drag_to_page(ctx: &Context) {
    let areas = enclosing(ctx);
    let page = innermost_page(ctx, &areas).map(|page| coast_of(ctx, page));
    let Some(page) = page.filter(|page| page.max_offset.y > EDGE_EPS) else {
        ctx.stop_dragging();
        return;
    };

    ctx.set_dragged_id(page.area.with(DRAG_AREA));
}

fn is_scroll_dragging(ui: &Ui, scroll_id: Id) -> bool {
    ui.ctx().is_being_dragged(scroll_id.with(DRAG_AREA))
        || ui.ctx().is_being_dragged(scroll_id.with(0_usize))
        || ui.ctx().is_being_dragged(scroll_id.with(1_usize))
}

fn apply_wheel(ui: &Ui, enabled: Vec2b, coast: &mut Coast) {
    let impulses: Vec<Vec2> = ui.input(|i| {
        let shift = i.modifiers.shift;
        i.events
            .iter()
            .filter_map(|event| {
                let Event::MouseWheel { unit, delta, modifiers, .. } = *event else {
                    return None;
                };
                let mut mods = modifiers;
                mods.shift |= shift;
                wheel_impulse(enabled, unit, delta, mods)
            })
            .collect()
    });

    for dvel in impulses {
        if mark_wheel_taken(ui) {
            continue;
        }
        coast.impulse(dvel, enabled);
    }
}

/// Velocity in scroll-offset space (positive = pan down / right).
fn wheel_impulse(enabled: impl Into<Vec2b>, unit: MouseWheelUnit, delta: Vec2, modifiers: Modifiers) -> Option<Vec2> {
    let enabled = enabled.into();
    let (px, gain) = match unit {
        MouseWheelUnit::Line => (vec2(-delta.x * 60.0, -delta.y * 60.0), WHEEL_GAIN),
        MouseWheelUnit::Point => (vec2(-delta.x, -delta.y), PIXEL_GAIN),
        MouseWheelUnit::Page => (vec2(-delta.x * 800.0, -delta.y * 800.0), PIXEL_GAIN),
    };

    let shift = modifiers.shift;
    let mut dvel = Vec2::ZERO;
    let mut take = false;

    if enabled[0] {
        let dx = if shift { px.x + px.y } else { px.x };
        if dx.abs() > 0.5 {
            dvel.x = dx * gain;
            take = true;
        }
    }

    if enabled[1] && !shift && px.y.abs() > 0.5 {
        dvel.y = px.y * gain;
        take = true;
    }

    take.then_some(dvel)
}

fn mark_wheel_taken(ui: &Ui) -> bool {
    let key = Id::new(WHEEL_TAKEN);
    let pass = ui.ctx().cumulative_pass_nr();

    ui.ctx().data_mut(|d| {
        if d.get_temp::<u64>(key) == Some(pass) {
            true
        } else {
            d.insert_temp(key, pass);
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn scroll_ids_are_stable() {
        let a = Id::new("cinebox-scroll-page");
        let b = Id::new("cinebox-scroll-page");
        assert_eq!(a, b);
    }

    #[test]
    fn shift_converts_vertical_wheel_lines_to_horizontal() {
        let Some(dvel) = wheel_impulse([true, false], MouseWheelUnit::Line, vec2(0.0, 1.0), Modifiers::SHIFT) else {
            panic!("shift+wheel on a row");
        };
        assert!(dvel.x.abs() > 0.5);
        assert_eq!(dvel.y, 0.0);
        assert!(wheel_impulse([true, false], MouseWheelUnit::Line, vec2(0.0, 1.0), Modifiers::NONE,).is_none());
    }

    #[test]
    fn shift_disables_vertical_wheel_on_page() {
        assert!(wheel_impulse([false, true], MouseWheelUnit::Line, vec2(0.0, 1.0), Modifiers::SHIFT,).is_none());
        assert!(wheel_impulse([false, true], MouseWheelUnit::Line, vec2(0.0, 1.0), Modifiers::NONE,).is_some());
    }

    #[test]
    fn horizontal_hit_rect_does_not_cover_rows_below() {
        let inner = Rect::from_min_size(pos2(0.0, 80.0), vec2(800.0, 720.0));
        let hit = hit_rect(inner, vec2(4000.0, 280.0), Vec2b::new(true, false));
        assert_eq!(hit.height(), 280.0);
        assert_eq!(hit.width(), 800.0);
        assert!(!hit.contains(pos2(40.0, 400.0)), "pointer on a lower row must miss the first shelf");
    }

    #[test]
    fn hover_rect_uses_layout_origin_not_clipped_inner() {
        let clip = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 220.0));
        let clipped_inner = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 600.0));
        let content = vec2(4000.0, 72.0);
        let enabled = Vec2b::new(true, false);
        let band = |top: f32, bottom: f32, inner: Rect| Band { origin: pos2(0.0, top), bottom, inner, content };

        let offscreen = hover_rect(&band(-180.0, -108.0, clipped_inner), enabled, clip);
        assert!(
            !offscreen.contains(pos2(80.0, 40.0)),
            "off-screen shelf must not steal the viewport, hit={offscreen:?}"
        );

        let visible = hover_rect(&band(40.0, 112.0, clipped_inner), enabled, clip);
        assert!(visible.contains(pos2(80.0, 70.0)), "visible lower shelf should receive the pointer, hit={visible:?}");
        assert!(!visible.contains(pos2(80.0, 20.0)), "visible shelf must not cover the viewport top, hit={visible:?}");

        let squeezed_inner = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 10.0));
        let squeezed = hover_rect(&band(40.0, 42.0, squeezed_inner), enabled, clip);
        assert!(
            squeezed.contains(pos2(80.0, 70.0)),
            "clipped inner height must not shrink the shelf hit, hit={squeezed:?}"
        );
    }

    #[test]
    fn inertia_decays_and_stops() {
        let mut coast = Coast { max_offset: vec2(0.0, 800.0), ..Coast::default() };
        coast.impulse(vec2(0.0, 800.0), Vec2b::new(false, true));
        assert!(coast.moving());
        let mut t = 0.0;
        let mut moved = false;
        for _ in 0..180 {
            t += 1.0 / 60.0;
            if coast.step(1.0 / 60.0).y.abs() > 0.15 {
                moved = true;
            }
        }
        assert!(moved);
        assert!(t > 0.5, "coast should last a noticeable moment, t={t}");
        assert!(!coast.moving(), "coasting should die out, t={t}");
    }

    #[test]
    fn coast_stops_at_bottom_instead_of_overshooting() {
        let max_offset = vec2(0.0, 200.0);
        let mut coast = Coast { offset: vec2(0.0, 198.0), vel: vec2(0.0, 900.0), max_offset, ..Coast::default() };
        let delta = coast.step(1.0 / 60.0);
        coast.offset += delta;
        coast.clamp_edges(Vec2b::new(false, true));
        assert_eq!(coast.offset.y, 200.0);
        assert_eq!(coast.vel.y, 0.0);
        assert!(!coast.moving());
    }

    #[test]
    fn coast_stops_at_top_instead_of_overshooting() {
        let max_offset = vec2(0.0, 200.0);
        let mut coast = Coast { offset: vec2(0.0, 2.0), vel: vec2(0.0, -900.0), max_offset, ..Coast::default() };
        let delta = coast.step(1.0 / 60.0);
        coast.offset += delta;
        coast.clamp_edges(Vec2b::new(false, true));
        assert_eq!(coast.offset.y, 0.0);
        assert_eq!(coast.vel.y, 0.0);
    }

    #[test]
    fn wheel_into_a_wall_is_ignored() {
        let mut coast = Coast { offset: Vec2::ZERO, max_offset: vec2(0.0, 200.0), ..Coast::default() };
        coast.impulse(vec2(0.0, -800.0), Vec2b::new(false, true));
        assert!(!coast.moving());

        coast.offset = vec2(0.0, 200.0);
        coast.impulse(vec2(0.0, 800.0), Vec2b::new(false, true));
        assert!(!coast.moving());

        coast.impulse(vec2(0.0, -800.0), Vec2b::new(false, true));
        assert!(coast.moving());
        assert!(coast.vel.y < 0.0);
    }
}
