pub(crate) mod backdrop;
pub(crate) mod button;
pub(crate) mod chips;
pub(crate) mod chrome;
pub(crate) mod combo;
pub(crate) mod compact_nav;
pub(crate) mod dialog;
pub(crate) mod drawer;
pub(crate) mod field;
pub(crate) mod filters;
pub(crate) mod flyout;
pub(crate) mod focus;
pub(crate) mod heading;
pub(crate) mod icon;
pub(crate) mod intro;
pub(crate) mod lazy_grid;
pub(crate) mod lazy_rows;
pub(crate) mod lists;
pub(crate) mod media_row;
pub(crate) mod menu;
pub(crate) mod multiselect;
pub(crate) mod overscan;
pub(crate) mod page_state;
pub(crate) mod poster;
pub(crate) mod rail;
pub(crate) mod rating;
pub(crate) mod scroll;
pub(crate) mod search;
pub(crate) mod skeleton;
pub(crate) mod text;
pub(crate) mod toggle;

use egui::{Align, Direction, Layout, RichText, Sense, Ui, UiBuilder, Vec2, vec2};

use crate::theme::Theme;

const PAGE_SPINNER: f32 = 56.0;
const PAGE_COPY_MAX_W: f32 = 480.0;
const PAGE_BODY_FALLBACK_H: f32 = 96.0;

/// Claim the leftover clip rect so status UI can sit in the middle of a list pane.
fn fill_remaining(ui: &mut Ui) -> Option<egui::Rect> {
    let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
    if rect.height() < 8.0 {
        return None;
    }

    ui.advance_cursor_after_rect(rect);
    Some(rect)
}

/// Full-page loading spinner, centered, no caption.
pub(crate) fn page_spinner(ui: &mut Ui, theme: &Theme) {
    let Some(rect) = fill_remaining(ui) else {
        return;
    };

    ui.scope_builder(
        UiBuilder::new().max_rect(rect).layout(Layout::centered_and_justified(Direction::TopDown)),
        |ui| {
            ui.add(egui::Spinner::new().size(PAGE_SPINNER).color(theme.muted));
        },
    );
}

/// A small spinner with what is running beside it, as in place of a check's result.
pub(crate) fn busy_line(ui: &mut Ui, theme: &Theme, caption: &str) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().color(theme.muted));
        ui.label(text::note(theme, caption));
    });
}

/// A list with nothing in it: the note centered in what is left of the pane,
/// and under it what to do about it.
pub(crate) fn empty_page(ui: &mut Ui, theme: &Theme, title: &str, hint: Option<&str>) {
    in_remaining(ui, |ui| {
        ui.label(RichText::new(title).font(theme.title_font(theme.text_display)).color(theme.muted));
        let Some(hint) = hint else {
            return;
        };

        ui.add_space(6.0);
        ui.label(text::plain(hint, theme.text_body, theme.muted_bright));
    });
}

fn in_remaining<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let rect = fill_remaining(ui)?;
    let id = ui.id().with("page-body");
    let mut out = None;

    ui.scope_builder(
        UiBuilder::new().max_rect(rect).layout(Layout::centered_and_justified(Direction::TopDown)),
        |ui| {
            let slot = body_slot(ui, id, rect.width());
            ui.scope_builder(UiBuilder::new().max_rect(slot).layout(Layout::top_down(Align::Center)), |ui| {
                ui.set_width(slot.width());
                out = Some(add(ui));
                remember_body_size(ui, id);
            });
        },
    );

    out
}

fn body_slot(ui: &mut Ui, id: egui::Id, pane_w: f32) -> egui::Rect {
    let width = PAGE_COPY_MAX_W.min(pane_w);
    let last = ui.ctx().data(|data| data.get_temp::<Vec2>(id));
    let size = fit_slot(ui.ctx(), last.unwrap_or(vec2(width, PAGE_BODY_FALLBACK_H)), width);
    let (slot, _) = ui.allocate_exact_size(size, Sense::hover());

    slot
}

/// On a phone a body measured wider than the pane would widen the next
/// frame's slot past the screen, and its text would wrap off both edges.
fn fit_slot(ctx: &egui::Context, size: Vec2, width: f32) -> Vec2 {
    if crate::platform::compact(ctx).is_none() {
        return size;
    }

    vec2(size.x.min(width), size.y)
}

fn remember_body_size(ui: &Ui, id: egui::Id) {
    let measured = ui.min_size();
    let last = ui.ctx().data(|data| data.get_temp::<Vec2>(id));
    let same = last.is_some_and(|prev| (prev - measured).length() < 0.5);
    if same {
        return;
    }

    ui.ctx().data_mut(|data| data.insert_temp(id, measured));
    ui.ctx().request_repaint();
}
