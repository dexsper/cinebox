//! Custom title bar: drag, window controls, back, settings, and search.

use egui::{
    CursorIcon, Id, Margin, Rect, Response, Sense, Ui, Vec2, ViewportCommand, pos2, vec2, viewport::ResizeDirection,
};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::{
    ICON_ARROW_BACK, ICON_CLOSE, ICON_FULLSCREEN, ICON_FULLSCREEN_EXIT, ICON_REMOVE, ICON_SETTINGS,
};
use rust_i18n::t;

use crate::app::nav::{NavAction, Screen};
use crate::theme::Theme;
use crate::widgets::search::{self, SearchBar, SquareButton};
use crate::widgets::{button, focus};

const RESIZE_GRIP: f32 = 6.0;
const SEARCH_INSET: f32 = 8.0;
/// Phone title bar height below the status bar: room for tap-sized buttons.
const COMPACT_BAR_H: f32 = 52.0;
/// Height of the search field, and the side of the square buttons beside it.
const COMPACT_SEARCH_H: f32 = 40.0;
const SETTINGS_ID: &str = "cinebox-header-settings";
/// Side padding of a phone's pages, which the search field lines up with.
pub(crate) const COMPACT_PAD: f32 = 12.0;

/// What the title bar shows around the search field this frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Header {
    pub screen: Screen,

    pub is_settings_open: bool,

    /// Centers the Back button on that x (the side rail's icon column) when set.
    pub back_x: Option<f32>,
}

/// How a title bar button looks at rest and under the pointer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChromeLook {
    Plain,

    /// Lit at rest: the drawer it opens is showing.
    Lit,

    /// Turns red under the pointer.
    Close,
}

pub(crate) fn header(ui: &mut Ui, theme: &Theme, header: Header, search: &mut SearchBar) -> Option<NavAction> {
    if crate::platform::compact(ui.ctx()).is_some() {
        return compact_header(ui, theme, header.is_settings_open, search);
    }

    let Header { screen, is_settings_open: settings_open, back_x } = header;
    let mut action = None;
    let profile = crate::platform::profile(ui.ctx());
    let height = bar_height(ui.ctx(), theme);
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let edge = crate::platform::edge_inset(ui.ctx());
    let controls = bar - Margin::symmetric(edge.left, 0);

    ui.painter().rect_filled(bar, 0.0, theme.chrome_bg);
    ui.painter().hline(bar.x_range(), bar.bottom() - 1.0, egui::Stroke::new(1.0, theme.window_edge));

    ui.scope_builder(egui::UiBuilder::new().max_rect(controls), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.horizontal_centered(|ui| {
            let away_from_home = settings_open || !matches!(screen, Screen::Home);
            let show_back = away_from_home && !profile.has_system_back();
            if back_slot(ui, theme, controls, show_back, back_x) {
                action = Some(NavAction::GoBack);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                if profile.is_desktop_window() {
                    window_buttons(ui, theme);
                }
                let look = if settings_open { ChromeLook::Lit } else { ChromeLook::Plain };
                let settings = chrome_btn(ui, theme, ICON_SETTINGS, t!("nav.settings").as_ref(), look);
                if settings.clicked() {
                    action = Some(NavAction::OpenSettings);
                }

                let remaining = ui.available_size();
                let (middle, _) = ui.allocate_exact_size(remaining, Sense::hover());
                if let Some(nav) = search_and_drag(ui, theme, search, controls, middle) {
                    action = Some(nav);
                }

                let [field, mic] = search::stop_ids();
                focus::group(ui.ctx(), vec![field, mic, settings.id], field);
            });
        });
    });

    action
}

/// Height of the bar [`header`] draws; the rail and drawers start below it.
#[must_use]
pub(crate) fn bar_height(ctx: &egui::Context, theme: &Theme) -> f32 {
    let bar_h = if crate::platform::compact(ctx).is_some() { COMPACT_BAR_H } else { theme.title_bar_h };
    bar_h + crate::platform::edge_inset(ctx).topf()
}

/// A phone's title bar: the system has Back, so the search field runs from
/// the page's left padding to the settings button. Created in the same order
/// as [`header`]: settings, then the field and its microphone.
fn compact_header(ui: &mut Ui, theme: &Theme, is_settings_open: bool, search: &mut SearchBar) -> Option<NavAction> {
    let ctx = ui.ctx().clone();
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), bar_height(&ctx, theme)), Sense::hover());
    let edge = crate::platform::edge_inset(&ctx);
    let controls = bar - Margin { left: edge.left, right: edge.right, top: edge.top, bottom: 0 };

    ui.painter().rect_filled(bar, 0.0, theme.chrome_bg);
    ui.painter().hline(bar.x_range(), bar.bottom() - 1.0, egui::Stroke::new(1.0, theme.window_edge));

    let field_top = controls.center().y - COMPACT_SEARCH_H * 0.5;
    let side = Vec2::splat(COMPACT_SEARCH_H);
    let settings_min = pos2(controls.right() - COMPACT_PAD - side.x, field_top);
    let settings_rect = Rect::from_min_size(settings_min, side);
    let hint = t!("nav.settings");
    let id = Id::new(SETTINGS_ID);
    let square = SquareButton { id, icon: ICON_SETTINGS, hint: hint.as_ref(), is_lit: is_settings_open };
    let settings = search::square_button(ui, theme, settings_rect, square);

    let mut action = settings.clicked().then_some(NavAction::OpenSettings);

    let field_min = pos2(controls.left() + COMPACT_PAD, field_top);
    let field_max = pos2(settings_rect.left() - search::MIC_GAP, field_top + COMPACT_SEARCH_H);
    if let Some(nav) = search.show(ui, theme, Rect::from_min_max(field_min, field_max)) {
        action = Some(nav);
    }

    let [field, mic] = search::stop_ids();
    focus::group(&ctx, vec![field, mic, settings.id], field);

    action
}

/// Back button at the leading edge, or centered on `center_x` when a rail sits below.
/// The slot is reserved even when hidden so the search bar does not shift.
fn back_slot(ui: &mut Ui, theme: &Theme, bar: Rect, show: bool, center_x: Option<f32>) -> bool {
    let label = t!("nav.back");
    let Some(center_x) = center_x else {
        ui.add_space(6.0);
        if !show {
            return false;
        }

        return chrome_btn(ui, theme, ICON_ARROW_BACK, label.as_ref(), ChromeLook::Plain).clicked();
    };

    let size = Vec2::splat(theme.title_bar_h - 8.0);
    let slot_w = center_x - bar.left() + size.x * 0.5;
    let (slot, _) = ui.allocate_exact_size(vec2(slot_w, bar.height()), Sense::hover());
    if !show {
        return false;
    }

    let rect = Rect::from_center_size(pos2(center_x, slot.center().y), size);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        chrome_btn(ui, theme, ICON_ARROW_BACK, label.as_ref(), ChromeLook::Plain).clicked()
    })
    .inner
}

/// 1px edge so an undecorated window still has a clear outline.
pub(crate) fn window_outline(ui: &Ui, theme: &Theme) {
    ui.painter().rect_stroke(ui.max_rect(), 0.0, egui::Stroke::new(1.0, theme.window_edge), egui::StrokeKind::Inside);
}

/// Side and bottom resize grips. Skips the title bar so chrome buttons stay clickable.
pub(crate) fn resize_edges(ui: &Ui, theme: &Theme) {
    if ui.input(|i| i.viewport().maximized).unwrap_or(false) {
        return;
    }

    let rect = ui.max_rect();
    let g = RESIZE_GRIP;
    let top = rect.top() + theme.title_bar_h;

    hit_resize(
        ui,
        Rect::from_min_max(pos2(rect.left(), top), pos2(rect.left() + g, rect.bottom() - g)),
        ResizeDirection::West,
        CursorIcon::ResizeWest,
        "w",
    );
    hit_resize(
        ui,
        Rect::from_min_max(pos2(rect.right() - g, top), pos2(rect.right(), rect.bottom() - g)),
        ResizeDirection::East,
        CursorIcon::ResizeEast,
        "e",
    );
    hit_resize(
        ui,
        Rect::from_min_max(pos2(rect.left() + g, rect.bottom() - g), pos2(rect.right() - g, rect.bottom())),
        ResizeDirection::South,
        CursorIcon::ResizeSouth,
        "s",
    );
    hit_resize(
        ui,
        Rect::from_min_max(pos2(rect.left(), rect.bottom() - g), pos2(rect.left() + g, rect.bottom())),
        ResizeDirection::SouthWest,
        CursorIcon::ResizeSouthWest,
        "sw",
    );
    hit_resize(
        ui,
        Rect::from_min_max(pos2(rect.right() - g, rect.bottom() - g), pos2(rect.right(), rect.bottom())),
        ResizeDirection::SouthEast,
        CursorIcon::ResizeSouthEast,
        "se",
    );
}

fn hit_resize(ui: &Ui, rect: Rect, dir: ResizeDirection, cursor: CursorIcon, id: &'static str) {
    let response = ui.interact(rect, Id::new(("cinebox-resize", id)), Sense::drag());
    if response.hovered() {
        ui.ctx().set_cursor_icon(cursor);
    }

    if response.drag_started() {
        hand_pointer_to_os(ui.ctx(), ViewportCommand::BeginResize(dir));
    }
}

fn window_buttons(ui: &mut Ui, theme: &Theme) {
    let maximized = ui.input(|i| i.viewport().maximized).unwrap_or(false);
    let close = window_btn(ui, theme, ICON_CLOSE, t!("window.close").as_ref(), ChromeLook::Close);
    if close.clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
    }

    let max_icon = if maximized { ICON_FULLSCREEN_EXIT } else { ICON_FULLSCREEN };
    let max_hint = if maximized { t!("window.restore") } else { t!("window.maximize") };

    if window_btn(ui, theme, max_icon, max_hint.as_ref(), ChromeLook::Plain).clicked() {
        toggle_maximized(ui);
    }

    let minimize = window_btn(ui, theme, ICON_REMOVE, t!("window.minimize").as_ref(), ChromeLook::Plain);
    if minimize.clicked() {
        ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
    }
}

fn toggle_maximized(ui: &Ui) {
    let maximized = ui.input(|i| i.viewport().maximized).unwrap_or(false);
    ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
}

fn search_and_drag(ui: &mut Ui, theme: &Theme, search: &mut SearchBar, bar: Rect, middle: Rect) -> Option<NavAction> {
    let search_rect = centered_search_rect(bar, middle, theme.search_h);

    if crate::platform::profile(ui.ctx()).is_desktop_window() {
        let left_drag = Rect::from_min_max(middle.min, pos2(search_rect.left(), middle.bottom()));
        let right_drag = Rect::from_min_max(pos2(search_rect.right(), middle.top()), middle.max);

        title_drag(ui, left_drag, "left");
        title_drag(ui, right_drag, "right");
    }

    search.show(ui, theme, search_rect)
}

fn centered_search_rect(bar: Rect, middle: Rect, height: f32) -> Rect {
    let max_w = (middle.width() - SEARCH_INSET * 2.0).max(0.0);
    let search_w = search::SEARCH_W.min(max_w);
    let max_h = (middle.height() - SEARCH_INSET).max(0.0);
    let search_h = height.min(max_h);

    let desired = Rect::from_center_size(pos2(bar.center().x, middle.center().y), vec2(search_w, search_h));

    let min_left = middle.left() + SEARCH_INSET;
    let max_right = middle.right() - SEARCH_INSET;
    let mut rect = desired;

    let overflows_left = rect.left() < min_left;
    if overflows_left {
        rect = rect.translate(vec2(min_left - rect.left(), 0.0));
    }

    let overflows_right = rect.right() > max_right;
    if overflows_right {
        rect = rect.translate(vec2(max_right - rect.right(), 0.0));
    }

    rect
}

fn title_drag(ui: &Ui, rect: Rect, id: &'static str) {
    if rect.width() < 1.0 {
        return;
    }

    let drag = ui.interact(rect, Id::new(("cinebox-title-drag", id)), Sense::click_and_drag());

    if drag.drag_started() {
        hand_pointer_to_os(ui.ctx(), ViewportCommand::StartDrag);
    }

    if drag.double_clicked() {
        toggle_maximized(ui);
    }
}

fn os_grab_id() -> Id {
    Id::new("cinebox-os-pointer-grab")
}

/// Starts a window move/resize that the OS runs with its own pointer grab.
fn hand_pointer_to_os(ctx: &egui::Context, cmd: ViewportCommand) {
    ctx.data_mut(|d| d.insert_temp(os_grab_id(), true));
    ctx.send_viewport_cmd(cmd);
}

/// Wayland and X11 compositors swallow the button release that ends a window
/// move/resize, so egui keeps the title bar "dragged" and suppresses hover
/// everywhere until the next click. Synthesize that release on the next pass.
pub(crate) fn release_after_os_grab(ctx: &egui::Context, raw_input: &mut egui::RawInput) {
    let grabbed = ctx.data_mut(|d| d.remove_temp::<bool>(os_grab_id()).unwrap_or(false));
    if !grabbed {
        return;
    }

    let (still_down, pos) = ctx.input(|i| {
        let pos = i.pointer.latest_pos().or_else(|| i.pointer.interact_pos());
        (i.pointer.primary_down(), pos)
    });

    if !still_down {
        return;
    }

    raw_input.events.push(egui::Event::PointerButton {
        pos: pos.unwrap_or_default(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: ctx.input(|i| i.modifiers),
    });
}

fn chrome_btn(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, hint: &str, look: ChromeLook) -> Response {
    let response = button::pointing(icon_btn(ui, theme, icon, hint, look));
    focus::chrome_mark(&response);

    response
}

/// Minimize, maximize and close: the keys never reach them, as they never reach an OS title bar's.
fn window_btn(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, hint: &str, look: ChromeLook) -> Response {
    icon_btn(ui, theme, icon, hint, look).on_hover_cursor(CursorIcon::PointingHand)
}

fn icon_btn(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, hint: &str, look: ChromeLook) -> Response {
    let size = Vec2::splat(theme.title_bar_h - 8.0);
    let idle = if look == ChromeLook::Lit { theme.chrome_btn_hover } else { theme.chrome_btn_idle };
    let hover = if look == ChromeLook::Close { theme.chrome_close_hover } else { theme.chrome_btn_hover };

    let clicked = ui
        .scope(|ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            widgets.inactive.bg_fill = idle;
            widgets.inactive.weak_bg_fill = idle;
            widgets.hovered.bg_fill = hover;
            widgets.hovered.weak_bg_fill = hover;
            widgets.active.bg_fill = hover;
            widgets.active.weak_bg_fill = hover;

            ui.add(
                egui::Button::new(icon.rich_text().size(theme.text_icon).color(theme.title))
                    .stroke(egui::Stroke::NONE)
                    .corner_radius(4)
                    .min_size(size),
            )
        })
        .inner;

    let enabled = clicked.enabled();
    clicked.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, hint));
    clicked.on_hover_text(hint)
}
