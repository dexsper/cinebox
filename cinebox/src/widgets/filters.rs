//! What the pages with a filter drawer share: the button that opens it, its header and the groups under it.

use egui::{Align, Layout, Response, Sense, Ui, Vec2, vec2};
use egui_material_icons::icons::{ICON_CLOSE, ICON_FILTER_LIST};
use rust_i18n::t;

use super::button::{self, Opts};
use super::{focus, heading, scroll, text};
use crate::platform;
use crate::theme::{EDGE_W, Theme};

/// Of the button on a wide screen, so that its count does not move what is after it.
pub(crate) const BUTTON_W: f32 = 152.0;
const HEADER_GAP: f32 = 6.0;
/// Between the header and the groups.
const GROUPS_TOP: f32 = 12.0;
/// Between a group's label, its controls and the rule after them.
const ITEM_GAP: f32 = 10.0;

/// What the button that opens the drawer shows.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Status {
    pub is_open: bool,

    /// How many filters are set.
    pub count: usize,
}

pub(crate) fn open_button(ui: &mut Ui, theme: &Theme, min_size: Vec2, status: Status) -> Response {
    let Status { is_open, count } = status;
    let title = t!("filter.filters");
    let label = if count > 0 { format!("{title} ({count})") } else { title.into_owned() };

    let pad_y = button::icon_label_pad_y(ui, theme, ICON_FILTER_LIST, min_size.y);
    let opts = Opts::secondary(min_size).selected(is_open || count > 0).pad_y(pad_y);

    button::icon_label_response(ui, theme, ICON_FILTER_LIST, &label, opts)
}

/// Of a control beside chips with text: as tall as they are, or what a finger needs on a phone.
#[must_use]
pub(crate) fn control_height(ui: &Ui, theme: &Theme) -> f32 {
    if platform::compact(ui.ctx()).is_some() {
        button::TOUCH_H
    } else {
        button::label_size(ui, theme, "", Opts::chip(false)).y
    }
}

/// The title, Reset while `filters` are not `cleared`, and a cross; `true` when the cross was pressed. The focus starts
/// on what the drawer has under it.
pub(crate) fn header<T: PartialEq>(ui: &mut Ui, theme: &Theme, filters: &mut T, cleared: T) -> bool {
    let height = control_height(ui, theme);
    let size = vec2(ui.available_width(), height);

    let row = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = HEADER_GAP;
        heading::drawer(ui, theme, t!("filter.filters").as_ref());

        // The cursor already stands one gap past the title, so this puts the cross flush with the right edge of the
        // groups, which leave room for the scroll bar.
        let close_w = button::icon_width(ui, theme, ICON_CLOSE).max(height);
        let room = ui.available_width() - f32::from(scroll::SCROLL_GUTTER) - close_w;

        if *filters == cleared {
            ui.add_space(room.max(0.0));
            // The cross has the same id as after Reset, and so it can take over the focus.
            ui.skip_ahead_auto_ids(1);

            return close_button(ui, theme, height).clicked();
        }

        let label = t!("filter.reset");
        let opts = Opts { min_size: vec2(button::CHIP_MIN_W, height), ..Opts::chip(false) };
        let reset_w = button::label_size(ui, theme, &label, opts).x + HEADER_GAP;
        ui.add_space((room - reset_w).max(0.0));
        let reset = button::label_response(ui, theme, &label, opts);
        let close = close_button(ui, theme, height);

        if reset.clicked() {
            if reset.has_focus() {
                close.request_focus();
            }

            *filters = cleared;
        }

        close.clicked()
    });

    focus::prefer_next(ui.ctx());

    row.inner
}

fn close_button(ui: &mut Ui, theme: &Theme, height: f32) -> Response {
    let label = t!("window.close");
    let pad_y = button::icon_label_pad_y(ui, theme, ICON_CLOSE, height);
    let opts = Opts::secondary(Vec2::splat(height)).pad_y(pad_y);
    let icon = ICON_CLOSE.rich_text().size(theme.text_icon).color(theme.title);

    button::add_named(ui, theme, icon, opts, Some(&label)).on_hover_text(label.as_ref())
}

/// The part of the drawer under its [`header`].
pub(crate) fn groups(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(GROUPS_TOP);
    scroll::vertical(ui, id, |ui| {
        ui.spacing_mut().item_spacing.y = ITEM_GAP;
        add(ui);
    });
}

pub(crate) fn group_label(ui: &mut Ui, theme: &Theme, label: &str) {
    ui.label(text::field_label(theme, label));
}

/// Between two groups.
pub(crate) fn rule(ui: &mut Ui, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), EDGE_W), Sense::hover());

    ui.painter().hline(rect.x_range(), rect.center().y, theme.edge());
}
