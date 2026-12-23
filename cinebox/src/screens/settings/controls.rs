//! Shared styled controls for the settings drawer.

use cinebox_core::SecretString;
use egui::{
    Align, Color32, FontId, Label, Layout, Rect, Response, Sense, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2,
    vec2,
};
use egui_async::Bind;
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::{
    ICON_ARROW_BACK, ICON_AUTO_FIX_HIGH, ICON_CHEVRON_RIGHT, ICON_DELETE_SWEEP, ICON_SPEED,
};
use rust_i18n::t;

use super::category::Entry;
use super::speed::{self, SpeedMeter};
use crate::i18n::errors::UserError;
use crate::i18n::tr;
use crate::platform::{self, TextPurpose};
use crate::services::Services;
use crate::services::jobs::JobError;
use crate::theme::Theme;
use crate::widgets::chips;
use crate::widgets::combo::Choices;
use crate::widgets::text;
use crate::widgets::{self, button, field};

const CATEGORY_H: f32 = 72.0;
const ICON_WELL: f32 = 40.0;
const TOGGLE_W: f32 = 44.0;
const TOGGLE_H: f32 = 26.0;
const TOGGLE_GAP: f32 = 12.0;
const HINT_GAP: f32 = 3.0;
/// The switch beside a row that opens a page, with room around it for a finger.
const SWITCH_COLUMN_W: f32 = TOGGLE_W + 2.0 * TOGGLE_GAP;
const ROW_PAD_Y: f32 = 4.0;
const ACTION_H: f32 = 36.0;
const NAV_PAD: Vec2 = vec2(12.0, 10.0);
const NAV_GAP: f32 = 12.0;

/// A field's caption and hint, and the id its control keys its state with.
#[derive(Clone, Copy)]
pub(super) struct Labeled<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub hint: Option<&'a str>,
}

/// A labeled text field; its label also keys the field's state.
#[derive(Clone, Copy)]
pub(super) struct TextRow<'a> {
    pub label: &'a str,
    pub hint: Option<&'a str>,
    pub placeholder: &'a str,
    pub purpose: TextPurpose,
}

/// A button that starts a check, and its caption.
#[derive(Clone, Copy)]
pub(super) struct Action<'a> {
    pub icon: MaterialIcon,
    pub label: &'a str,
}

/// A row that opens a page of the drawer.
#[derive(Clone, Copy)]
pub(super) struct NavRow<'a> {
    pub icon: MaterialIcon,

    pub title: &'a str,

    pub subtitle: &'a str,

    pub id: &'a str,

    /// Texts of any length, cut to one line each.
    pub is_cut: bool,
}

/// What a [`nav_switch_row`] was used for.
pub(super) struct SwitchRow {
    pub row: Response,
    pub is_switched: bool,
}

pub(super) fn category_row(ui: &mut Ui, theme: &Theme, entry: &Entry) -> Response {
    let title = tr(entry.title);
    let subtitle = tr(entry.subtitle);
    let row = NavRow { icon: entry.icon, title: &title, subtitle: &subtitle, id: entry.key, is_cut: false };

    nav_row(ui, theme, &row)
}

pub(super) fn wizard_row(ui: &mut Ui, theme: &Theme) -> bool {
    let title = t!("settings.run_wizard");
    let subtitle = t!("settings.run_wizard_hint");
    let row = NavRow { icon: ICON_AUTO_FIX_HIGH, title: &title, subtitle: &subtitle, id: "run-wizard", is_cut: false };

    nav_row(ui, theme, &row).clicked()
}

/// A [`nav_row`] with a switch of its own at the right.
pub(super) fn nav_switch_row(ui: &mut Ui, theme: &Theme, nav: &NavRow<'_>, is_on: bool) -> SwitchRow {
    let row_w = (ui.available_width() - SWITCH_COLUMN_W).max(1.0);
    let narrowed = |row_ui: &mut Ui| {
        row_ui.set_max_width(row_w);
        nav_row(row_ui, theme, nav)
    };
    let row = ui.scope(narrowed).inner;

    let column = Rect::from_min_size(row.rect.right_top(), vec2(SWITCH_COLUMN_W, row.rect.height()));
    let switch_rect = Rect::from_center_size(column.center(), vec2(TOGGLE_W, TOGGLE_H));
    let mut knob = ui.new_child(UiBuilder::new().max_rect(switch_rect));
    paint_switch(&mut knob, theme, is_on);

    let switch = hit_on_top(ui, column, "switch");
    let is_enabled = switch.enabled();
    switch.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, is_enabled, is_on, nav.title));

    SwitchRow { row, is_switched: switch.clicked() }
}

fn nav_row(ui: &mut Ui, theme: &Theme, nav: &NavRow<'_>) -> Response {
    let row_w = ui.available_width();
    let is_growing = platform::compact(ui.ctx()).is_some() && !nav.is_cut;
    let text_w = nav_text_width(ui, theme, row_w);
    let height = if is_growing { nav_row_height(ui, theme, nav, text_w) } else { CATEGORY_H };
    let (rect, _) = ui.allocate_exact_size(vec2(row_w, height), Sense::hover());
    let fill_slot = ui.painter().add(egui::Shape::Noop);

    let inner = rect.shrink2(NAV_PAD);
    let mut row = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));

    row.style_mut().interaction.selectable_labels = false;
    icon_well(&mut row, theme, nav.icon);

    row.add_space(NAV_GAP);
    row.vertical(|text| {
        if is_growing || nav.is_cut {
            text.set_max_width(text_w);
        }

        let title = Label::new(text::title(theme, nav.title, theme.text_section));
        let subtitle = Label::new(text::note(theme, nav.subtitle));
        text.add(if nav.is_cut { title.truncate() } else { title });
        text.add(if nav.is_cut { subtitle.truncate() } else { subtitle });
    });

    row.with_layout(Layout::right_to_left(Align::Center), |trailing| {
        trailing.label(ICON_CHEVRON_RIGHT.rich_text().size(theme.text_icon_lg).color(theme.muted));
    });

    // Last so it sits above labels and eats the click instead of text selection.
    let response = hit_on_top(ui, rect, nav.id);
    let fill = button::row_fill(theme, &response, button::RowFills { idle: Color32::TRANSPARENT, selected: None });
    let radius = theme.rounding(theme.radius_card);
    ui.painter().set(fill_slot, egui::Shape::rect_filled(rect, radius, fill));

    response
}

/// Room for the title and subtitle between the icon well and the chevron.
fn nav_text_width(ui: &Ui, theme: &Theme, row_w: f32) -> f32 {
    let chevron = ICON_CHEVRON_RIGHT.codepoint.to_owned();
    let chevron_font = FontId::new(theme.text_icon_lg, ICON_CHEVRON_RIGHT.font_family());
    let chevron_w = ui.painter().layout_no_wrap(chevron, chevron_font, theme.muted).size().x;
    let item_gap = ui.spacing().item_spacing.x;

    (row_w - 2.0 * NAV_PAD.x - ICON_WELL - NAV_GAP - chevron_w - 2.0 * item_gap).max(1.0)
}

/// On a phone the title and subtitle wrap and the row grows to hold them.
fn nav_row_height(ui: &Ui, theme: &Theme, nav: &NavRow<'_>, text_w: f32) -> f32 {
    let title_font = theme.title_font(theme.text_section);
    let title = ui.painter().layout(nav.title.to_owned(), title_font, theme.title, text_w);
    let subtitle = ui.painter().layout(nav.subtitle.to_owned(), theme.ui_font(theme.text_small), theme.muted, text_w);
    let text_h = title.size().y + ui.spacing().item_spacing.y + subtitle.size().y;

    (text_h.max(ICON_WELL) + 2.0 * NAV_PAD.y).max(CATEGORY_H)
}

/// Taller on a phone, where a finger presses it.
fn control_height(ui: &Ui, height: f32) -> f32 {
    if platform::compact(ui.ctx()).is_some() { button::TOUCH_H } else { height }
}

fn icon_well(ui: &mut Ui, theme: &Theme, icon: MaterialIcon) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(ICON_WELL), Sense::hover());
    ui.painter().rect_filled(rect, theme.rounding(theme.radius_card), theme.input_bg);

    ui.new_child(UiBuilder::new().max_rect(rect)).centered_and_justified(|ui| {
        ui.label(icon.rich_text().size(theme.text_icon_lg).color(theme.title));
    });
}

pub(super) fn nav_header(ui: &mut Ui, theme: &Theme, title: &str) -> bool {
    let back_side = control_height(ui, 32.0);
    let row_h = control_height(ui, 36.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
    let mut row = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));

    let back = button::add(
        &mut row,
        theme,
        ICON_ARROW_BACK.rich_text().size(theme.text_icon_md).color(theme.title),
        button::Opts::secondary(vec2(back_side, back_side)),
    )
    .on_hover_text(t!("nav.back").as_ref())
    .clicked();

    row.add_space(8.0);
    row.add(Label::new(text::title(theme, title, theme.text_heading)).truncate());

    back
}

fn error_line(ui: &mut Ui, theme: &Theme, text: &str) {
    ui.label(text::error(theme, text));
}

/// Why the settings could not be loaded or saved, if so.
pub(super) fn paint_errors(ui: &mut Ui, svc: &Services, theme: &Theme) {
    if let Some(error) = &svc.load_error {
        error_line(ui, theme, t!("settings.load_error").as_ref());
        error_line(ui, theme, error);
    }

    if let Some(error) = &svc.save_error {
        error_line(ui, theme, &format!("{} {error}", t!("settings.could_not_save")));
    }
}

pub(super) fn toggle_row(ui: &mut Ui, theme: &Theme, label: &str, hint: Option<&str>, value: &mut bool) -> bool {
    let row_w = ui.available_width();
    let text_w = (row_w - TOGGLE_W - TOGGLE_GAP).max(1.0);

    let label_font = theme.ui_font(theme.text_label);
    let label_galley = ui.painter().layout(label.to_owned(), label_font, theme.label, text_w);

    let label_h = label_galley.size().y;
    let hint_galley = hint.map(|hint| {
        let font = theme.ui_font(theme.text_caption);
        ui.painter().layout(hint.to_owned(), font, theme.muted, text_w)
    });

    let hint_h = hint_galley.as_ref().map(|galley| galley.size().y);
    let text_h = toggle_text_height(label_h, hint_h);
    let inner_h = toggle_inner_height(text_h);
    let height = toggle_row_height(text_h);
    let (rect, _) = ui.allocate_exact_size(vec2(row_w, height), Sense::hover());
    let text_top = rect.top() + ROW_PAD_Y + (inner_h - text_h) * 0.5;

    ui.painter().galley(pos2(rect.left(), text_top), label_galley, theme.label);

    if let Some(hint_galley) = hint_galley {
        let hint_y = text_top + label_h + HINT_GAP;
        ui.painter().galley(pos2(rect.left(), hint_y), hint_galley, theme.muted);
    }

    let toggle_top = rect.top() + ROW_PAD_Y + (inner_h - TOGGLE_H) * 0.5;
    let toggle_rect = Rect::from_min_size(pos2(rect.right() - TOGGLE_W, toggle_top), vec2(TOGGLE_W, TOGGLE_H));

    let mut knob = ui.new_child(UiBuilder::new().max_rect(toggle_rect));
    paint_switch(&mut knob, theme, *value);

    if !hit_on_top(ui, rect, label).clicked() {
        return false;
    }

    *value = !*value;
    true
}

fn toggle_text_height(label_h: f32, hint_h: Option<f32>) -> f32 {
    let Some(hint_h) = hint_h else {
        return label_h;
    };

    label_h + HINT_GAP + hint_h
}

fn toggle_inner_height(text_h: f32) -> f32 {
    text_h.max(TOGGLE_H)
}

fn toggle_row_height(text_h: f32) -> f32 {
    toggle_inner_height(text_h) + ROW_PAD_Y * 2.0
}

fn paint_switch(ui: &mut Ui, theme: &Theme, on: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(TOGGLE_W, TOGGLE_H), Sense::hover());
    let radius = theme.rounding(TOGGLE_H / 2.0);

    let fill = if on { theme.btn_primary_bg } else { theme.toggle_off };

    ui.painter().rect_filled(rect, radius, fill);

    let pad = 3.0;
    let knob_r = (TOGGLE_H - pad * 2.0) / 2.0;
    let knob_x = if on { rect.right() - pad - knob_r } else { rect.left() + pad + knob_r };

    let knob = if on { theme.btn_primary_fg } else { theme.title };

    let knob_pos = pos2(knob_x, rect.center().y);
    ui.painter().circle_filled(knob_pos, knob_r, knob);
}

/// Returns the raw draft once it commits (see [`field::committed_edit`]).
pub(super) fn text_row(ui: &mut Ui, theme: &Theme, row: TextRow<'_>, value: &str) -> Option<String> {
    field_label(ui, theme, row.label, row.hint);
    let id = ui.make_persistent_id(("settings-text", row.label));
    let prompt = field::Prompt { placeholder: row.placeholder, purpose: row.purpose };

    field::committed_edit(ui, theme, id, value, prompt)
}

/// Returns the raw draft once it commits (see [`field::committed_edit`]).
pub(super) fn secret_row(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    hint: Option<&str>,
    secret: &SecretString,
) -> Option<String> {
    field_label(ui, theme, label, hint);
    let id = ui.make_persistent_id(("settings-secret", label));
    let prompt = field::Prompt { placeholder: "", purpose: TextPurpose::Secret };

    field::committed_edit(ui, theme, id, secret.expose(), prompt)
}

pub(super) fn select_row<T: Copy + PartialEq + std::fmt::Display>(
    ui: &mut Ui,
    theme: &Theme,
    field: Labeled<'_>,
    value: &mut T,
    options: &[T],
) -> bool {
    field_label(ui, theme, field.label, field.hint);
    widgets::combo::show(ui, theme, field.id, value, options)
}

pub(super) fn select_row_with<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    field: Labeled<'_>,
    value: &mut T,
    choices: Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    field_label(ui, theme, field.label, field.hint);
    widgets::combo::show_with(ui, theme, field.id, value, choices)
}

pub(super) fn multiselect_chip_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    field: Labeled<'_>,
    selected: &mut Vec<T>,
    choices: Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    field_label(ui, theme, field.label, field.hint);
    chips::multi_row(ui, theme, selected, choices.options, choices.label)
}

/// One chip per option, on while the option is not in `hidden`.
pub(super) fn visibility_chip_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &Theme,
    field: Labeled<'_>,
    hidden: &mut Vec<T>,
    choices: Choices<'_, T, impl Fn(T) -> String>,
) -> bool {
    let Choices { options, label: option_label } = choices;
    field_label(ui, theme, field.label, field.hint);
    let mut changed = false;

    chips::row(ui, |ui| {
        for option in options {
            let shown = !hidden.contains(option);
            let opts = button::Opts::chip(shown);
            if button::label(ui, theme, &option_label(*option), opts) {
                chips::toggle(hidden, *option);
                changed = true;
            }
        }
    });

    changed
}

pub(super) fn probe_row<F, Fut>(
    ui: &mut Ui,
    theme: &Theme,
    action: Action<'_>,
    bind: &mut Bind<String, JobError>,
    start: F,
) where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<String, JobError>> + Send + 'static,
{
    ui.add_space(4.0);
    let clicked = action_button(ui, theme, action.icon, action.label, true);
    let busy = bind.is_pending();
    if clicked && !busy {
        bind.clear();
        bind.request(start());
    }

    show_probe(ui, bind, theme);
}

pub(super) fn speed_test_row<F, Fut>(
    ui: &mut Ui,
    theme: &Theme,
    meter: &SpeedMeter,
    bind: &mut Bind<(), JobError>,
    start: F,
) where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<(), JobError>> + Send + 'static,
{
    speed::paint(ui, theme, meter);
    ui.add_space(10.0);

    let busy = meter.is_busy();
    let clicked = action_button(ui, theme, ICON_SPEED, t!("settings.speed_test").as_ref(), true);
    if clicked && !busy {
        meter.begin();
        bind.clear();
        bind.request(start());
    }

    if meter.needs_repaint() {
        ui.ctx().request_repaint();
    }
}

pub(super) fn clear_cache_row(ui: &mut Ui, theme: &Theme) -> bool {
    ui.add_space(4.0);
    action_button(ui, theme, ICON_DELETE_SWEEP, t!("settings.clear_cache").as_ref(), false)
}

fn field_label(ui: &mut Ui, theme: &Theme, label: &str, hint: Option<&str>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = HINT_GAP;
        ui.label(text::field_label(theme, label));

        let Some(hint) = hint else {
            return;
        };

        ui.label(text::caption(theme, hint));
    });
}

pub(super) fn action_button(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, label: &str, primary: bool) -> bool {
    let width = ui.available_width();
    let size = vec2(width, control_height(ui, ACTION_H));

    button::icon_label(ui, theme, icon, label, action_opts(primary, size))
}

fn action_opts(primary: bool, size: Vec2) -> button::Opts {
    if primary {
        return button::Opts::primary(size);
    }

    button::Opts::secondary(size)
}

fn hit_on_top(ui: &mut Ui, rect: Rect, id: &str) -> Response {
    button::click_rect(ui, ui.id().with(id), rect)
}

/// What a running check shows in place of its result.
pub(super) fn probe_spinner(ui: &mut Ui, theme: &Theme) {
    widgets::busy_line(ui, theme, t!("wizard.checking").as_ref());
}

fn show_probe(ui: &mut Ui, bind: &mut Bind<String, JobError>, theme: &Theme) {
    if bind.is_pending() {
        probe_spinner(ui, theme);
        return;
    }

    match bind.read() {
        None => {}
        Some(Ok(msg)) => {
            ui.label(text::success(theme, msg));
        }
        Some(Err(error)) => {
            let msg = UserError::from(error).summary();
            ui.label(text::error(theme, msg));
        }
    }
}
