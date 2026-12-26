//! Left navigation rail: icons only, widening over the content with labels while hovered. The menu scrolls between Back
//! at the top and Settings at the bottom, which stay in place.

use egui::{Area, CornerRadius, Id, Order, Rect, Response, Sense, Ui, pos2, vec2};
use egui_material_icons::icons::{ICON_ARROW_BACK, ICON_SETTINGS};
use rust_i18n::t;

use crate::app::nav::{NavAction, RailEntry};
use crate::platform;
use crate::theme::Theme;
use crate::widgets::button::click_rect;
use crate::widgets::focus::{self, FocusMark, Reach};
use crate::widgets::menu::{self, Button, Look, Menu, Uncovered};

/// Width of the icon column while collapsed.
pub(crate) const WIDTH: f32 = 60.0;
const EXPANDED_W: f32 = 216.0;
const ITEM_H: f32 = 44.0;
const ITEM_INSET: f32 = 8.0;
const EXPAND_SECS: f32 = 0.16;
/// The title bar's 1px bottom rule spans `bottom - 1.5 ..= bottom - 0.5`. The rail covers it
/// and starts its own edge at the rule's top, so bar and rail meet in one clean corner.
const BAR_RULE_TOP: f32 = 1.5;
const BAR_RULE_BOTTOM: f32 = 0.5;

/// What the rail shows this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rail {
    /// The entry on screen, which is marked.
    pub active: Option<RailEntry>,

    /// The entry that led to the screen. The D-pad enters the menu there when nothing is marked.
    pub origin: RailEntry,

    /// How far Right looks over the page from the app's own entries.
    pub reach: Reach,

    pub back: BackButton,

    pub settings: SettingsButton,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BackButton {
    /// The device has a Back of its own.
    Absent,

    /// There is nothing to go back to. It keeps its place, so that the entries never move under the pointer.
    Idle,

    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsButton {
    /// The title bar has it.
    Absent,

    Closed,

    Open,
}

/// Where the items go on the rail this frame.
#[derive(Debug, Clone, Copy)]
struct Column {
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

/// The entries of the menu, between Back and Settings.
struct Entries<'a> {
    menu: &'a Menu,

    active: Option<RailEntry>,

    reach: Reach,

    /// Where the first one goes.
    top: f32,
}

impl Column {
    fn item(self, top: f32) -> Rect {
        let size = vec2(self.width - ITEM_INSET * 2.0, ITEM_H);

        Rect::from_min_size(pos2(self.left + ITEM_INSET, top), size)
    }

    fn look(self, is_active: bool) -> Look {
        Look { is_active, is_open: false, reveal: self.reveal, full_w: EXPANDED_W - ITEM_INSET * 2.0 }
    }
}

/// Paint the rail along the left edge of `body`, which starts at the title bar's bottom edge.
/// Returns what was clicked this frame.
pub(crate) fn show(parent: &Ui, body: Rect, theme: &Theme, rail: Rail) -> Option<NavAction> {
    let ctx = parent.ctx();
    let menu = menu::follow(ctx, rail.active);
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
        let column = Column { left: column_left, right: rect.right(), width: column_w, reveal };
        let room_end = pos2(rect.right(), body.bottom() - edges.bottomf());
        let mut room = Rect::from_min_max(pos2(column_left, body.top()), room_end);

        let back_rect = column.item(room.top() + ITEM_INSET);
        let settings_rect = column.item(room.bottom() - ITEM_INSET - ITEM_H);

        // Between the top of the menu's room and the first entry.
        let mut top_gap = ITEM_INSET;
        if rail.back != BackButton::Absent {
            room.min.y = back_rect.bottom();
            top_gap = menu::GAP;
        }

        if rail.settings != SettingsButton::Absent {
            room.max.y = settings_rect.top();
        }

        // In the order of their places, which is that of the focus.
        let back = back_button(ui, theme, back_rect, column, rail.back);
        let height = top_gap + menu::height(menu.rows(), ITEM_H) + ITEM_INSET;
        let entry = menu::fit(ui, room, height, theme.chrome_bg, |ui, content| {
            let top = content.top() + top_gap;
            let entries = Entries { menu: &menu, active: rail.active, reach: rail.reach, top };

            items(ui, theme, column, &entries)
        });
        let settings = settings_button(ui, theme, settings_rect, column, rail.settings);

        back.or(entry.map(NavAction::OpenRail)).or(settings)
    });

    let entry = menu.current(rail.active).or_else(|| menu.current(Some(rail.origin)));
    let first = menu.rows().next().map(|row| row.id);
    if let Some(entry) = entry.or(first) {
        let rows = menu.rows().map(|row| row.id);
        let members = std::iter::once(back_id()).chain(rows).chain([settings_id()]);
        focus::group(ctx, members.collect(), entry);
    }

    shown.inner
}

fn back_id() -> Id {
    Id::new("cinebox-rail-back")
}

fn settings_id() -> Id {
    Id::new("cinebox-rail-settings")
}

fn back_button(ui: &Ui, theme: &Theme, rect: Rect, column: Column, back: BackButton) -> Option<NavAction> {
    let response = match back {
        BackButton::Absent => return None,
        BackButton::Idle => ui.interact(rect, back_id(), Sense::hover()),
        BackButton::Ready => click_rect(ui, back_id(), rect),
    };

    let button = Button { icon: ICON_ARROW_BACK, title: &t!("nav.back") };
    beside_page(ui.ctx(), &response, Reach::LevelOrBar);
    menu::paint_button(ui, theme, &response, button, column.look(false));

    response.clicked().then_some(NavAction::GoBack)
}

fn settings_button(ui: &Ui, theme: &Theme, rect: Rect, column: Column, settings: SettingsButton) -> Option<NavAction> {
    let is_open = match settings {
        SettingsButton::Absent => return None,
        SettingsButton::Closed => false,
        SettingsButton::Open => true,
    };

    let button = Button { icon: ICON_SETTINGS, title: &t!("nav.settings") };
    let response = click_rect(ui, settings_id(), rect);
    beside_page(ui.ctx(), &response, Reach::LevelOrBar);
    menu::paint_button(ui, theme, &response, button, column.look(is_open));

    response.clicked().then_some(NavAction::OpenSettings)
}

/// Open, the rail covers the page's first column: the D-pad measures from its closed edge.
fn beside_page(ctx: &egui::Context, item: &Response, reach: Reach) {
    let collapsed = Rect::from_min_size(item.rect.min, vec2(WIDTH - ITEM_INSET * 2.0, ITEM_H));

    focus::beside_page(ctx, item.id, collapsed, reach);
}

/// Returns the entry clicked.
fn items(ui: &Ui, theme: &Theme, column: Column, entries: &Entries<'_>) -> Option<RailEntry> {
    let &Entries { menu, active, reach, top } = entries;
    let ctx = ui.ctx();
    let current = menu.current(active);
    let mut clicked = None;

    for placed in menu::place(menu.rows(), top, ITEM_H) {
        if let Some(y) = placed.rule {
            ui.painter().hline((column.left + ITEM_INSET)..=(column.right - ITEM_INSET), y, theme.edge());
        }

        let row = placed.row;
        let response = click_rect(ui, row.id, column.item(placed.top));
        beside_page(ctx, &response, if row.is_of_plugin() { Reach::Level } else { reach });

        let look = Look { is_open: menu.is_open(row.id), ..column.look(current == Some(row.id)) };
        menu::paint(ui, theme, &response, row, look);

        if response.clicked() {
            clicked = menu::press(ctx, row);
        }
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

    menu.has(focused) || is_button(focused)
}

/// Back or Settings, which are no rows of the menu.
fn is_button(id: Id) -> bool {
    id == back_id() || id == settings_id()
}

/// The D-pad is on the rail.
#[cfg(test)]
pub(crate) fn focused(ctx: &egui::Context) -> bool {
    let focused = ctx.memory(egui::Memory::focused);
    focused.is_some_and(|id| menu::has_row(ctx, id) || is_button(id))
}

/// The D-pad was on an entry of the menu when this frame's keys arrived. Back and Settings lead to no page of the menu,
/// and so they do not count.
#[must_use]
pub(crate) fn had_focus(ctx: &egui::Context) -> bool {
    focus::focused_before_input(ctx).is_some_and(|id| menu::has_row(ctx, id))
}

/// One of the app's own items, for the maps of the D-pad.
#[cfg(test)]
pub(crate) fn is_item(id: Id) -> bool {
    is_button(id) || Menu::default().rows().any(|row| row.id == id)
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
