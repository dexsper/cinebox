//! What starts the strip over the shelves of a section and over its Discover grid: the sort and the Filters button.

use cinebox_core::MediaKind;
use cinebox_tmdb::DiscoverSort;
use egui::{Align, AsIdSalt, Layout, Popup, Response, Ui, vec2};
use rust_i18n::t;

use crate::platform;
use crate::theme::Theme;
use crate::widgets::combo::{self, Choices, Closed};
use crate::widgets::filters::{self, Status};
use crate::widgets::{button, scroll};

const GAP: f32 = 6.0;

pub(crate) fn show<R>(ui: &mut Ui, theme: &Theme, id: impl AsIdSalt, add: impl FnOnce(&mut Ui) -> R) -> R {
    scroll::horizontal(ui, id, |ui| {
        // Or the chips would be centered in a lower row than the boxes make.
        ui.spacing_mut().interact_size.y = filters::control_height(ui, theme);

        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            add(ui)
        });

        row.inner
    })
}

/// The sort the user picked. While none is `chosen`, the box says what it is for.
pub(crate) fn sort_box(
    ui: &mut Ui,
    theme: &Theme,
    kind: MediaKind,
    chosen: Option<DiscoverSort>,
) -> Option<DiscoverSort> {
    let options: Vec<Option<DiscoverSort>> = DiscoverSort::available(kind).iter().copied().map(Some).collect();
    let labels = options.iter().copied().chain([None]).map(label);
    let height = filters::control_height(ui, theme);
    let size = vec2(combo::fit_width(ui, labels), height);
    let mut sort = chosen;

    let field = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        let choices = Choices { options: &options, label };

        combo::show_sized(ui, theme, Closed { id: "discover-sort", height }, &mut sort, choices)
    });
    let closed = field.inner;

    combo::close_out_of_view(ui, &closed);

    if !closed.changed() {
        return None;
    }

    // OK of a remote leaves the list open, and the choice may lead to another page: the list must not go on over it,
    // and Back has to find the focus on the box.
    Popup::close_id(ui.ctx(), Popup::default_response_id(&closed));
    if platform::profile(ui.ctx()).is_directional() {
        closed.request_focus();
    }

    sort
}

fn label(sort: Option<DiscoverSort>) -> String {
    let Some(sort) = sort else { return t!("discover.sort").into_owned() };

    crate::i18n::discover_sort_label(sort).into_owned()
}

pub(crate) fn filters_button(ui: &mut Ui, theme: &Theme, status: Status) -> Response {
    let min_w = if platform::compact(ui.ctx()).is_some() { button::CHIP_MIN_W } else { filters::BUTTON_W };
    let min_size = vec2(min_w, filters::control_height(ui, theme));

    filters::open_button(ui, theme, min_size, status)
}
