//! The filters of a section: a box with options for each, side by side.

use std::collections::BTreeMap;

use cinebox_plugins::{Filter, Language};
use egui::{Align, Context, Layout, Ui, vec2};

use crate::platform;
use crate::theme::Theme;
use crate::widgets::combo::{self, Choices, Closed};
use crate::widgets::poster::{Wrap, wrap_lines};
use crate::widgets::{button, scroll, text};

/// Between the title of a filter and its box.
const TITLE_GAP: f32 = 8.0;
/// Between a box and the title of the next filter.
const FILTER_GAP: f32 = 18.0;

/// Longer titles are cut. The box and the open list of the longest one still fit the narrowest phone.
const MAX_TITLE_W: f32 = 160.0;
const MAX_OPTION_W: f32 = 220.0;

/// Ids of the options by the ids of their filters, as the plugin gets them.
pub(super) type Chosen = BTreeMap<String, String>;

#[derive(Debug, Default)]
pub(super) struct SectionFilters {
    filters: Vec<OpenFilter>,
}

#[derive(Debug)]
struct OpenFilter {
    /// Has options.
    filter: Filter,

    /// A position in its options.
    chosen: usize,

    /// All positions in its options.
    positions: Vec<usize>,

    labels: Option<Labels>,
}

/// What a filter shows. Kept because a filter may have hundreds of options, and all of them have to be measured.
#[derive(Debug)]
struct Labels {
    language: Language,

    pixels_per_point: f32,

    title: String,

    options: Vec<String>,

    /// Of the closed box, wide enough for any of the options.
    box_width: f32,
}

impl SectionFilters {
    /// Where nothing is `chosen`, or nothing that is still there, the first option is. A filter without options is
    /// left out: there is nothing to choose in it.
    #[must_use]
    pub(super) fn new(filters: Vec<Filter>, chosen: &Chosen) -> Self {
        let with_options = filters.into_iter().filter(|filter| !filter.options.is_empty());

        let open = with_options.map(|filter| {
            let wanted = chosen.get(&filter.id);
            let position = filter.options.iter().position(|option| Some(&option.id) == wanted);
            let positions = (0..filter.options.len()).collect();

            OpenFilter { filter, chosen: position.unwrap_or_default(), positions, labels: None }
        });

        Self { filters: open.collect() }
    }

    #[must_use]
    pub(super) fn is_empty(&self) -> bool {
        self.filters.is_empty()
    }

    /// An option for every filter, those that the user did not touch included.
    #[must_use]
    pub(super) fn chosen(&self) -> Chosen {
        let pairs = self.filters.iter().map(|OpenFilter { filter, chosen, .. }| {
            let option = &filter.options[*chosen];

            (filter.id.clone(), option.id.clone())
        });

        pairs.collect()
    }

    /// `true` when another option was chosen.
    pub(super) fn ui(&mut self, ui: &mut Ui, theme: &Theme, language: Language) -> bool {
        let mut is_changed = false;

        scroll::horizontal(ui, "section-filters", |ui| {
            // Or the first title would be centered in a lower row than the boxes make.
            ui.spacing_mut().interact_size.y = box_height(ui.ctx());

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = TITLE_GAP;

                for (index, filter) in self.filters.iter_mut().enumerate() {
                    if index > 0 {
                        ui.add_space(FILTER_GAP - TITLE_GAP);
                    }

                    is_changed |= filter.ui(ui, theme, language);
                }
            });
        });

        is_changed
    }
}

impl OpenFilter {
    fn ui(&mut self, ui: &mut Ui, theme: &Theme, language: Language) -> bool {
        let Self { filter, chosen, positions, labels } = self;
        let pixels_per_point = ui.ctx().pixels_per_point();

        let labels = match labels.take() {
            Some(kept) if kept.fits(language, pixels_per_point) => labels.insert(kept),
            Some(_) | None => labels.insert(Labels::of(ui, theme, filter, language)),
        };

        ui.label(text::field_label(theme, &labels.title));

        let height = box_height(ui.ctx());
        let size = vec2(labels.box_width, height);
        let options = &labels.options;
        let field = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            let choices = Choices { options: positions, label: |position: usize| options[position].clone() };

            combo::show_sized(ui, theme, Closed { id: &filter.id, height }, chosen, choices)
        });
        let closed = field.inner;

        combo::close_out_of_view(ui, &closed);

        closed.changed()
    }
}

impl Labels {
    fn of(ui: &Ui, theme: &Theme, filter: &Filter, language: Language) -> Self {
        let title = cut(ui, theme, filter.title.get(language), theme.text_small, MAX_TITLE_W);
        let options = filter.options.iter().map(|option| option.title.get(language));
        let options: Vec<String> = options.map(|text| cut(ui, theme, text, theme.text_body, MAX_OPTION_W)).collect();
        let box_width = combo::fit_width(ui, options.iter().cloned());

        Self { language, pixels_per_point: ui.ctx().pixels_per_point(), title, options, box_width }
    }

    #[expect(clippy::float_cmp, reason = "text is measured anew after any change, however small")]
    fn fits(&self, language: Language, pixels_per_point: f32) -> bool {
        self.language == language && self.pixels_per_point == pixels_per_point
    }
}

fn box_height(ctx: &Context) -> f32 {
    if platform::compact(ctx).is_some() { button::TOUCH_H } else { combo::HEIGHT }
}

/// `text` in one line no wider than `width`.
fn cut(ui: &Ui, theme: &Theme, text: &str, font_size: f32, width: f32) -> String {
    let line = Wrap { color: theme.label, font_size, width, max_rows: 1 };
    let galley = wrap_lines(ui, theme, text, line);

    galley.rows.first().map(|row| row.text()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn filter(id: &str, options: &[&str]) -> Filter {
        let options: Vec<_> = options.iter().map(|option| json!({ "id": option, "title": option })).collect();

        serde_json::from_value(json!({ "id": id, "title": id, "options": options })).unwrap()
    }

    fn chosen(pairs: &[(&str, &str)]) -> Chosen {
        pairs.iter().map(|(filter, option)| ((*filter).to_owned(), (*option).to_owned())).collect()
    }

    #[test]
    fn the_first_option_is_chosen_until_another_one_is() {
        let filters = vec![filter("genre", &["all", "news"]), filter("sort", &["new", "old"])];

        let open = SectionFilters::new(filters, &chosen(&[("sort", "old")]));

        assert_eq!(open.chosen(), chosen(&[("genre", "all"), ("sort", "old")]));
    }

    #[test]
    fn an_option_that_is_gone_gives_way_to_the_first_one() {
        let open = SectionFilters::new(vec![filter("genre", &["all", "news"])], &chosen(&[("genre", "sport")]));

        assert_eq!(open.chosen(), chosen(&[("genre", "all")]));
    }

    #[test]
    fn a_filter_without_options_is_left_out() {
        let open = SectionFilters::new(vec![filter("genre", &[])], &Chosen::new());

        assert!(open.is_empty());
        assert_eq!(open.chosen(), Chosen::new());
    }
}
