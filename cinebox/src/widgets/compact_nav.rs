//! Phone navigation: a bar along the bottom while the phone stands upright, a
//! slim rail along the side while it lies on its side. Both offer Home, My
//! lists and a Sections menu with the catalog sections, so the side rail's six
//! entries fit a small screen. Taps only: nothing waits for hover.

use cinebox_core::Section;
use egui::{
    Align2, Area, Context, FontId, Frame, Id, Margin, Order, Popup, PopupCloseBehavior, Rect, RectAlign, Sense,
    SetOpenCommand, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2,
};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::ICON_VIDEO_LIBRARY;
use rust_i18n::t;

use crate::app::nav::RailEntry;
use crate::platform;
use crate::theme::Theme;
use crate::widgets::button::pointing;
use crate::widgets::poster::{self, Wrap};
use crate::widgets::rail::{self, ACCENT_W};

/// Height of the bottom bar above the gesture area.
const BAR_H: f32 = 56.0;
const HOME_D: f32 = 56.0;
/// How far Home stands out above the bar's top edge.
const HOME_RAISE: f32 = 12.0;
const HOME_ICON_GROWTH: f32 = 1.4;
/// A bottom bar slot's item keeps this far from the slot's sides.
const SLOT_INSET: f32 = 8.0;
const SLOT_ITEM_H: f32 = 48.0;
/// Width of the slim rail's item column, cutout not included.
const SLIM_W: f32 = 80.0;
const SLIM_INSET: f32 = 4.0;
const SLIM_ITEM_H: f32 = 56.0;
const ITEM_GAP: f32 = 4.0;
const LABEL_GAP: f32 = 2.0;
/// Length of the active item's accent bar, as on the side rail.
const ACCENT_LEN: f32 = 22.0;
const ACCENT_INSET: f32 = 10.0;
const MENU_W: f32 = 220.0;
const MENU_ITEM_H: f32 = 48.0;
const MENU_PAD: i8 = 8;
const MENU_GAP: f32 = 8.0;
/// Icon center and label start inside a menu row, as on the side rail.
const MENU_ICON_X: f32 = 22.0;
const MENU_LABEL_X: f32 = 52.0;

/// The three places the phone navigation offers, in reading order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Sections,
    Home,
    Library,
}

/// What a slot shows this frame.
struct SlotLook {
    icon: MaterialIcon,
    label: String,
    is_active: bool,
}

/// The bottom bar's height this frame, for whatever must stay clear of it.
#[derive(Clone, Copy)]
struct Cover {
    pass: u64,
    height: f32,
}

/// Room the bottom bar takes from the bottom of the screen: the bar, Home
/// standing out above it, and the gesture area below.
#[must_use]
pub(crate) fn bar_reserve(ctx: &Context) -> f32 {
    platform::edge_inset(ctx).bottomf() + BAR_H + HOME_RAISE
}

/// Room the slim rail takes from the left edge, cutout included.
#[must_use]
pub(crate) fn slim_width(ctx: &Context) -> f32 {
    platform::edge_inset(ctx).leftf() + SLIM_W
}

/// Points the bottom bar covers this frame; 0 where it is not shown.
#[must_use]
pub(crate) fn bottom_cover(ctx: &Context) -> f32 {
    let cover = ctx.data(|data| data.get_temp::<Cover>(cover_id()));
    let pass = ctx.cumulative_pass_nr();

    cover.filter(|cover| cover.pass == pass).map_or(0.0, |cover| cover.height)
}

fn cover_id() -> Id {
    Id::new("cinebox-compact-nav-cover")
}

fn menu_id() -> Id {
    Id::new("cinebox-sections-menu")
}

fn slot_id(slot: Slot) -> Id {
    Id::new(("cinebox-compact-nav", slot as u8))
}

/// The bar along the bottom of an upright phone. Returns the entry tapped
/// this frame. Hidden while the on-screen keyboard covers it.
pub(crate) fn bottom_bar(parent: &Ui, theme: &Theme, active: Option<RailEntry>) -> Option<RailEntry> {
    let ctx = parent.ctx();
    let edge = platform::edge_inset(ctx);
    if platform::keyboard_inset(ctx) > edge.bottomf() {
        return None;
    }

    let screen = ctx.content_rect();
    let bar_top = screen.bottom() - edge.bottomf() - BAR_H;
    let area_top = bar_top - HOME_RAISE;
    let area = Rect::from_min_max(pos2(screen.left(), area_top), screen.right_bottom());
    let row = Rect::from_min_max(
        pos2(screen.left() + edge.leftf(), bar_top),
        pos2(screen.right() - edge.rightf(), bar_top + BAR_H),
    );

    let cover = Cover { pass: ctx.cumulative_pass_nr(), height: area.height() };
    ctx.data_mut(|data| data.insert_temp(cover_id(), cover));

    let id = Id::new("cinebox-bottom-bar");
    let area_id = id.with("area");
    let shown = Area::new(area_id).order(Order::Middle).fixed_pos(area.min).constrain(false).show(ctx, |ui| {
        // Area hit-testing uses its content size, so claim the whole strip.
        ui.set_min_size(area.size());
        ui.interact(area, id, Sense::hover());

        let home = Rect::from_center_size(pos2(row.center().x, row.center().y - HOME_RAISE), vec2(HOME_D, HOME_D));
        let back = Rect::from_min_max(pos2(screen.left(), bar_top), screen.right_bottom());
        paint_bar(ui, theme, back, home);

        bar_slots(ui, theme, row, home, active)
    });

    shown.inner
}

/// The bar's background, with Home's disc standing out of its top edge.
fn paint_bar(ui: &Ui, theme: &Theme, back: Rect, home: Rect) {
    let painter = ui.painter();
    let radius = home.width() * 0.5;
    let rule = Stroke::new(1.0, theme.window_edge);

    painter.circle(home.center(), radius, theme.chrome_bg, rule);
    painter.rect_filled(back, 0.0, theme.chrome_bg);
    painter.hline(back.x_range(), back.top() + 0.5, rule);
    // The disc covers the bar's top rule, so Home reads as one raised button.
    painter.circle_filled(home.center(), radius - 0.5, theme.chrome_bg);
}

fn bar_slots(ui: &Ui, theme: &Theme, row: Rect, home: Rect, active: Option<RailEntry>) -> Option<RailEntry> {
    let slot_w = row.width() / 3.0;
    let item_inset = vec2(SLOT_INSET, (BAR_H - SLOT_ITEM_H) * 0.5);
    let sections_slot = Rect::from_min_size(row.min, vec2(slot_w, BAR_H));
    let library_slot = Rect::from_min_size(pos2(row.right() - slot_w, row.top()), vec2(slot_w, BAR_H));
    let sections_rect = sections_slot.shrink2(item_inset);

    let sections = sections_look(active);
    let sections_place = Place { slot: Slot::Sections, rect: sections_rect, accent: Accent::Bottom };
    let toggled = side_item(ui, theme, sections_place, &sections);
    let anchor = MenuAnchor { rect: sections_rect, align: RectAlign::TOP_START };
    let mut picked = sections_menu(ui, theme, anchor, toggled, active);

    if home_item(ui, theme, home, active == Some(RailEntry::Home)) {
        picked = Some(RailEntry::Home);
    }

    let library = entry_look(RailEntry::Library, active);
    let library_place = Place { slot: Slot::Library, rect: library_slot.shrink2(item_inset), accent: Accent::Bottom };
    if side_item(ui, theme, library_place, &library) {
        picked = Some(RailEntry::Library);
    }

    picked
}

/// The rail along the left edge of a phone on its side, starting below the
/// title bar at `body`'s top. Returns the entry tapped this frame.
pub(crate) fn slim_rail(parent: &Ui, body: Rect, theme: &Theme, active: Option<RailEntry>) -> Option<RailEntry> {
    let ctx = parent.ctx();
    let edge = platform::edge_inset(ctx).leftf();
    let rect = Rect::from_min_max(body.min, pos2(body.left() + edge + SLIM_W, body.bottom()));
    let id = Id::new("cinebox-slim-rail");

    let area_id = id.with("area");
    let shown = Area::new(area_id).order(Order::Middle).fixed_pos(rect.min).constrain(false).show(ctx, |ui| {
        ui.set_min_size(rect.size());
        ui.interact(rect, id, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, theme.chrome_bg);
        ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, theme.window_edge));

        let column = Rect::from_min_max(pos2(rect.left() + edge, rect.top()), rect.max);
        rail_items(ui, theme, column, active)
    });

    shown.inner
}

fn rail_items(ui: &Ui, theme: &Theme, column: Rect, active: Option<RailEntry>) -> Option<RailEntry> {
    let item_size = vec2(SLIM_W - SLIM_INSET * 2.0, SLIM_ITEM_H);
    let left = column.left() + SLIM_INSET;
    let mut top = column.top() + ITEM_GAP * 2.0;
    let mut picked = None;

    let home = Rect::from_min_size(pos2(left, top), item_size);
    let home_place = Place { slot: Slot::Home, rect: home, accent: Accent::Left };
    if side_item(ui, theme, home_place, &entry_look(RailEntry::Home, active)) {
        picked = Some(RailEntry::Home);
    }

    top += SLIM_ITEM_H + ITEM_GAP;
    let sections_rect = Rect::from_min_size(pos2(left, top), item_size);
    let sections = sections_look(active);
    let sections_place = Place { slot: Slot::Sections, rect: sections_rect, accent: Accent::Left };
    let toggled = side_item(ui, theme, sections_place, &sections);
    let anchor = MenuAnchor { rect: sections_rect, align: RectAlign::RIGHT_START };
    picked = sections_menu(ui, theme, anchor, toggled, active).or(picked);

    top += SLIM_ITEM_H + ITEM_GAP;
    let rule_y = top + ITEM_GAP;
    ui.painter().hline(left..=(left + item_size.x), rule_y, Stroke::new(1.0, theme.window_edge));

    top += ITEM_GAP * 3.0;
    let library = Rect::from_min_size(pos2(left, top), item_size);
    let library_place = Place { slot: Slot::Library, rect: library, accent: Accent::Left };
    if side_item(ui, theme, library_place, &entry_look(RailEntry::Library, active)) {
        picked = Some(RailEntry::Library);
    }

    picked
}

fn entry_look(entry: RailEntry, active: Option<RailEntry>) -> SlotLook {
    SlotLook { icon: rail::icon(entry), label: rail::label(entry).into_owned(), is_active: active == Some(entry) }
}

/// Inside a section the button stands for that section; elsewhere for all of them.
fn sections_look(active: Option<RailEntry>) -> SlotLook {
    let Some(RailEntry::Section(section)) = active else {
        let label = t!("rail.sections").into_owned();
        return SlotLook { icon: ICON_VIDEO_LIBRARY, label, is_active: false };
    };

    let entry = RailEntry::Section(section);
    SlotLook { icon: rail::icon(entry), label: rail::label(entry).into_owned(), is_active: true }
}

/// Which edge of an item carries the active accent: the one toward the screen edge.
#[derive(Clone, Copy)]
enum Accent {
    Left,
    Bottom,
}

/// Where an item sits and which of its edges marks it active.
#[derive(Clone, Copy)]
struct Place {
    slot: Slot,
    rect: Rect,
    accent: Accent,
}

/// An item with its icon above its label. `true` when tapped.
fn side_item(ui: &Ui, theme: &Theme, place: Place, look: &SlotLook) -> bool {
    let Place { slot, rect, accent } = place;
    let response = pointing(ui.interact(rect, slot_id(slot), Sense::click()));
    let is_active = look.is_active;
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, is_active, &look.label));

    let painter = ui.painter();
    painter.rect_filled(rect, theme.rounding(theme.radius_card), rail::item_fill(&response, is_active, theme));
    if is_active {
        paint_accent(ui, theme, rect, accent);
    }

    paint_stacked(ui, theme, rect, look);

    response.clicked()
}

fn paint_accent(ui: &Ui, theme: &Theme, rect: Rect, accent: Accent) {
    let bar = match accent {
        Accent::Left => {
            Rect::from_center_size(pos2(rect.left() + ACCENT_W * 0.5, rect.center().y), vec2(ACCENT_W, ACCENT_LEN))
        }
        Accent::Bottom => {
            Rect::from_center_size(pos2(rect.center().x, rect.bottom() - ACCENT_W * 0.5), vec2(ACCENT_LEN, ACCENT_W))
        }
    };

    ui.painter().rect_filled(bar, theme.rounding(ACCENT_W), theme.title);
}

/// Icon centered above a one-line label, the label cut short with an ellipsis
/// when the item is too narrow for it.
fn paint_stacked(ui: &Ui, theme: &Theme, rect: Rect, look: &SlotLook) {
    let foreground = if look.is_active { theme.title } else { theme.muted_bright };
    let painter = ui.painter();
    let icon = painter.layout_no_wrap(
        look.icon.codepoint.to_owned(),
        FontId::new(theme.text_icon_lg, look.icon.font_family()),
        foreground,
    );

    let wrap = Wrap { color: foreground, font_size: theme.text_caption, width: rect.width(), max_rows: 1 };
    let label = poster::wrap_lines(ui, theme, &look.label, wrap);

    let stack_h = icon.size().y + LABEL_GAP + label.size().y;
    let top = rect.center().y - stack_h * 0.5;
    let icon_pos = pos2(rect.center().x - icon.size().x * 0.5, top);
    let label_pos = pos2(rect.center().x - label.size().x * 0.5, top + icon.size().y + LABEL_GAP);

    painter.galley(icon_pos, icon, foreground);
    painter.galley(label_pos, label, foreground);
}

/// Home: a larger round button standing out of the bar, icon only.
fn home_item(ui: &Ui, theme: &Theme, disc: Rect, is_active: bool) -> bool {
    let response = pointing(ui.interact(disc, slot_id(Slot::Home), Sense::click()));
    let label = rail::label(RailEntry::Home);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, is_active, label.as_ref()));

    let painter = ui.painter();
    let fill = rail::item_fill(&response, is_active, theme);
    painter.circle_filled(disc.center(), disc.width() * 0.5 - 0.5, fill);

    let foreground = if is_active { theme.title } else { theme.muted_bright };
    let glyph = rail::icon(RailEntry::Home);
    let font = FontId::new(theme.text_icon_lg * HOME_ICON_GROWTH, glyph.font_family());
    painter.text(disc.center(), Align2::CENTER_CENTER, glyph.codepoint, font, foreground);

    if is_active {
        let accent_center = pos2(disc.center().x, disc.bottom() - ACCENT_INSET);
        let accent = Rect::from_center_size(accent_center, vec2(ACCENT_LEN, ACCENT_W));
        painter.rect_filled(accent, theme.rounding(ACCENT_W), theme.title);
    }

    response.clicked()
}

/// Where the Sections menu hangs: off this item, on this side.
#[derive(Clone, Copy)]
struct MenuAnchor {
    rect: Rect,
    align: RectAlign,
}

/// The catalog sections in a popup beside its button. Closes on a tap
/// outside and on Back (Escape), which egui's popup handles; Back does not
/// also leave the screen, since navigation yields to an open popup.
fn sections_menu(
    ui: &Ui,
    theme: &Theme,
    anchor: MenuAnchor,
    is_toggled: bool,
    active: Option<RailEntry>,
) -> Option<RailEntry> {
    let ctx = ui.ctx();
    let frame = Frame::new()
        .fill(theme.panel_elevated)
        .stroke(Stroke::new(1.0, theme.window_edge))
        .corner_radius(theme.rounding(theme.radius_dialog))
        .inner_margin(Margin::same(MENU_PAD));

    let shown = Popup::new(menu_id(), ctx.clone(), anchor.rect, ui.layer_id())
        .open_memory(is_toggled.then_some(SetOpenCommand::Toggle))
        .align(anchor.align)
        .gap(MENU_GAP)
        .width(MENU_W)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .frame(frame)
        .show(|ui| menu_rows(ui, theme, active))?;

    let section = shown.inner?;
    Popup::close_id(ctx, menu_id());

    Some(RailEntry::Section(section))
}

fn menu_rows(ui: &mut Ui, theme: &Theme, active: Option<RailEntry>) -> Option<Section> {
    let row_w = MENU_W - f32::from(MENU_PAD) * 2.0;
    ui.set_width(row_w);
    ui.spacing_mut().item_spacing.y = ITEM_GAP;
    let mut picked = None;

    for section in Section::ALL {
        let is_active = active == Some(RailEntry::Section(section));
        if menu_row(ui, theme, section, is_active) {
            picked = Some(section);
        }
    }

    picked
}

fn menu_row(ui: &mut Ui, theme: &Theme, section: Section, is_active: bool) -> bool {
    let entry = RailEntry::Section(section);
    let label = rail::label(entry);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), MENU_ITEM_H), Sense::hover());
    let row_id = Id::new(("cinebox-sections-menu-row", section.as_key()));
    let response = pointing(ui.interact(rect, row_id, Sense::click()));
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, is_active, label.as_ref()));

    let painter = ui.painter();
    painter.rect_filled(rect, theme.rounding(theme.radius_card), rail::item_fill(&response, is_active, theme));
    if is_active {
        paint_accent(ui, theme, rect, Accent::Left);
    }

    let foreground = if is_active { theme.title } else { theme.muted_bright };
    let glyph = rail::icon(entry);
    let icon_font = FontId::new(theme.text_icon_lg, glyph.font_family());
    painter.text(
        pos2(rect.left() + MENU_ICON_X, rect.center().y),
        Align2::CENTER_CENTER,
        glyph.codepoint,
        icon_font,
        foreground,
    );
    let label_pos = pos2(rect.left() + MENU_LABEL_X, rect.center().y);
    painter.text(label_pos, Align2::LEFT_CENTER, label.as_ref(), theme.ui_font(theme.text_label), foreground);

    response.clicked()
}
