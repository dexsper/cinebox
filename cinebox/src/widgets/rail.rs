//! Left navigation rail: icons only, widening over the content with labels while hovered.

use egui::{Area, CornerRadius, Id, Order, Rect, Sense, Ui, pos2, vec2};

use crate::app::nav::RailEntry;
use crate::platform;
use crate::theme::Theme;
use crate::widgets::button::click_rect;
use crate::widgets::focus::{self, FocusMark, Reach};
use crate::widgets::menu::{self, Look, Menu, Uncovered};

/// Width of the icon column while collapsed.
const WIDTH: f32 = 60.0;
const EXPANDED_W: f32 = 216.0;
const ITEM_H: f32 = 44.0;
const ITEM_INSET: f32 = 8.0;
const EXPAND_SECS: f32 = 0.16;
/// The title bar's 1px bottom rule spans `bottom - 1.5 ..= bottom - 0.5`. The rail covers it
/// and starts its own edge at the rule's top, so bar and rail meet in one clean corner.
const BAR_RULE_TOP: f32 = 1.5;
const BAR_RULE_BOTTOM: f32 = 0.5;

/// Where the items go on the rail this frame.
#[derive(Debug, Clone, Copy)]
struct Column {
    top: f32,

    left: f32,

    right: f32,

    width: f32,

    /// How far the rail has widened, from 0 (icons only) to 1 (full labels).
    reveal: f32,
}

/// Room the collapsed rail takes from the left edge; content is laid out against this.
#[must_use]
pub(crate) fn collapsed_width(ctx: &egui::Context) -> f32 {
    platform::edge_inset(ctx).leftf() + WIDTH
}

/// X of the rail's icon column for a rail whose left edge is `left`, so the title bar's
/// Back button can line up with the rail icons.
#[must_use]
pub(crate) fn column_center(ctx: &egui::Context, left: f32) -> f32 {
    left + platform::edge_inset(ctx).leftf() + WIDTH * 0.5
}

/// Paint the rail along the left edge of `body`, which starts at the title bar's bottom edge.
/// Returns the entry clicked this frame.
pub(crate) fn show(parent: &Ui, body: Rect, theme: &Theme, active: Option<RailEntry>) -> Option<RailEntry> {
    let ctx = parent.ctx();
    let menu = menu::follow(ctx, active);
    let is_focused = hold_focus(ctx, &menu);

    let id = Id::new("cinebox-rail");
    let is_hovered = ctx.read_response(id).is_some_and(|response| response.contains_pointer());
    let reveal = ctx.animate_bool_with_time(id.with("expand"), is_hovered || is_focused, EXPAND_SECS);
    // The background runs to the screen edge; the items keep clear of it.
    let edges = platform::edge_inset(ctx);
    let edge = edges.leftf();
    let column_w = egui::lerp(WIDTH..=EXPANDED_W, reveal);
    let width = edge + column_w;
    let rail_top = body.top() - BAR_RULE_TOP - BAR_RULE_BOTTOM;
    let rect = Rect::from_min_max(pos2(body.left(), rail_top), pos2(body.left() + width, body.bottom()));
    let edge_top = body.top() - BAR_RULE_TOP;

    let shown = Area::new(id.with("area")).order(Order::Middle).fixed_pos(rect.min).constrain(false).show(ctx, |ui| {
        // Area hit-testing uses its content size, so claim the whole strip.
        ui.set_min_size(rect.size());
        ui.interact(rect, id, Sense::hover());

        if reveal > 0.0 {
            let color = theme.overlay_at(reveal);
            let shadow = egui::epaint::Shadow { offset: [0, 0], blur: 24, spread: 0, color };
            // Only over the content: never onto the title bar or back over the rail.
            let content = Rect::from_min_max(pos2(rect.right(), body.top() - BAR_RULE_BOTTOM), body.right_bottom());
            ui.painter().with_clip_rect(content).add(shadow.as_shape(rect, CornerRadius::ZERO));
        }

        ui.set_clip_rect(rect);
        ui.painter().rect_filled(rect, 0.0, theme.chrome_bg);
        ui.painter().vline(rect.right() - 0.5, edge_top..=rect.bottom(), theme.edge());

        let column_left = rect.left() + edge;
        let room_end = pos2(rect.right(), body.bottom() - edges.bottomf());
        let room = Rect::from_min_max(pos2(column_left, body.top()), room_end);
        let height = menu::height(menu.rows(), ITEM_H) + ITEM_INSET * 2.0;

        menu::fit(ui, room, height, theme.chrome_bg, |ui, content| {
            let top = content.top() + ITEM_INSET;
            let column = Column { top, left: column_left, right: rect.right(), width: column_w, reveal };

            items(ui, theme, &menu, column, active)
        })
    });

    shown.inner
}

/// Returns the entry clicked.
fn items(ui: &Ui, theme: &Theme, menu: &Menu, column: Column, active: Option<RailEntry>) -> Option<RailEntry> {
    let Column { top, left, right, width, reveal } = column;
    let ctx = ui.ctx();
    let current = menu.current(active);
    let is_own_page = !matches!(active, Some(RailEntry::Plugin(_)));
    let mut clicked = None;

    for placed in menu::place(menu.rows(), top, ITEM_H) {
        if let Some(y) = placed.rule {
            ui.painter().hline((left + ITEM_INSET)..=(right - ITEM_INSET), y, theme.edge());
        }

        let row = placed.row;
        let item_size = vec2(width - ITEM_INSET * 2.0, ITEM_H);
        let rect = Rect::from_min_size(pos2(left + ITEM_INSET, placed.top), item_size);
        let response = click_rect(ui, row.id, rect);
        // Open, the rail covers the page's first column: the D-pad measures from its closed edge.
        let collapsed = Rect::from_min_size(rect.min, vec2(WIDTH - ITEM_INSET * 2.0, ITEM_H));
        // The app's own rows are beside the chips that its own pages begin with. Elsewhere the cone would lead into the
        // middle of a row of cards, or to the title bar.
        let reach = if is_own_page && !row.is_of_plugin() { Reach::Cone } else { Reach::Level };
        focus::beside_page(ctx, row.id, collapsed, reach);

        let look = Look {
            is_active: current == Some(row.id),
            is_open: menu.is_open(row.id),
            reveal,
            full_w: EXPANDED_W - ITEM_INSET * 2.0,
        };
        menu::paint(ui, theme, &response, row, look);

        if response.clicked() {
            clicked = menu::press(ctx, row);
        }
    }

    if let Some(current) = current {
        let members = menu.rows().map(|row| row.id).collect();
        focus::group(ctx, members, current);
    }

    clicked
}

/// Whether the D-pad is on the rail, which then opens with labels, as under the pointer. The D-pad goes to the header of
/// a group that was closed around it, or that Back returns into.
fn hold_focus(ctx: &egui::Context, menu: &Menu) -> bool {
    let Some(focused) = ctx.memory(egui::Memory::focused) else { return false };

    if let Some(header) = menu.header_hiding(focused) {
        ctx.memory_mut(|mem| mem.request_focus(header));
    }

    menu.has(focused)
}

/// The D-pad is on the rail.
#[cfg(test)]
pub(crate) fn focused(ctx: &egui::Context) -> bool {
    let focused = ctx.memory(egui::Memory::focused);
    focused.is_some_and(|id| menu::has_row(ctx, id))
}

/// The D-pad was on the rail when this frame's keys arrived.
#[must_use]
pub(crate) fn had_focus(ctx: &egui::Context) -> bool {
    focus::focused_before_input(ctx).is_some_and(|id| menu::has_row(ctx, id))
}

/// One of the app's own entries, for the maps of the D-pad.
#[cfg(test)]
pub(crate) fn is_item(id: Id) -> bool {
    Menu::default().rows().any(|row| row.id == id)
}

/// Puts the D-pad on `entry`, in a closed group too. `false` when the menu has no such entry.
pub(crate) fn focus(ctx: &egui::Context, entry: RailEntry) -> bool {
    let Some(row) = menu::uncover(ctx, entry) else { return false };

    match row {
        Uncovered::InView(id) => ctx.memory_mut(|mem| mem.request_focus(id)),
        Uncovered::NextFrame(id) => {
            focus::return_to(ctx, FocusMark { focused: Some(id), ..FocusMark::default() });
        }
    }

    true
}
