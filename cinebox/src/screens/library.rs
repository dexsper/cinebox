//! "My lists": the user's status lists and liked titles, filterable by section or by plugin.

use cinebox_core::{LibraryList, ListStatus, Section};
use cinebox_plugins::PluginId;
use egui::emath::GuiRounding as _;
use egui::{Ui, vec2};
use rust_i18n::t;

use super::paged::{self, GridStyle};
use super::tile::Tiled;
use crate::app::nav::NavAction;
use crate::services::Services;
use crate::services::library::{Library, LibraryView, ListFilter};
use crate::services::plugins::Plugins;
use crate::theme::Theme;
use crate::title::TitleCard;
use crate::widgets::button::{self, Opts};
use crate::widgets::chips;
use crate::widgets::heading;
use crate::widgets::icon::PLUGIN_ICON;
use crate::widgets::{self, lists, scroll};

/// How wide the name of a plugin gets on its chip, which has to fit the narrowest phone.
const PLUGIN_NAME_W: f32 = 200.0;

pub(crate) struct LibraryScreen {
    list: LibraryList,
    /// `None` shows everything.
    filter: Option<ListFilter>,
    is_scroll_reset: bool,
    tabs: LibraryView<Tabs>,
    titles: LibraryView<Vec<TitleCard>>,
}

/// What the tabs say of the library.
#[derive(Default)]
struct Tabs {
    /// How many titles the filter lets through in each list, in the order of [`LibraryList::ALL`].
    counts: [usize; LibraryList::ALL.len()],
    /// Those with cards in any list.
    plugins: Vec<PluginId>,
}

/// A chip picked in [`filter_tabs`].
#[derive(Debug, Clone, PartialEq, Eq)]
enum FilterPick {
    All,
    Only(ListFilter),
}

impl Default for LibraryScreen {
    fn default() -> Self {
        Self {
            list: LibraryList::Status(ListStatus::Watching),
            filter: None,
            is_scroll_reset: false,
            tabs: LibraryView::default(),
            titles: LibraryView::default(),
        }
    }
}

impl Tabs {
    fn new(library: &Library, filter: Option<&ListFilter>) -> Self {
        let counts = LibraryList::ALL.map(|list| library.count(list, filter));

        Self { counts, plugins: library.plugins() }
    }
}

impl LibraryScreen {
    pub(crate) fn seed(&mut self, list: LibraryList) {
        self.pick_list(list);
        self.is_scroll_reset = true;
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme) -> Option<NavAction> {
        let is_scroll_reset = std::mem::take(&mut self.is_scroll_reset);
        let library = &svc.library;
        let mut action = None;
        self.leave_lost_plugin(library);

        scroll::page(ui, "library-page", is_scroll_reset, |ui| {
            heading::page(ui, theme, t!("library.title").as_ref());

            let tabs = self.tabs.get(library, |library| Tabs::new(library, self.filter.as_ref()));
            let list = list_tabs(ui, theme, self.list, &tabs.counts);
            ui.add_space(6.0);
            let filter = filter_tabs(ui, theme, self.filter.as_ref(), &tabs.plugins, &svc.plugins);

            if let Some(list) = list {
                self.pick_list(list);
            }

            match filter {
                Some(FilterPick::All) => self.pick_filter(None),
                Some(FilterPick::Only(filter)) => self.pick_filter(Some(filter)),
                None => {}
            }

            ui.add_space(12.0);

            let titles = self.titles.get(library, |library| {
                let titles = library.list(self.list, self.filter.as_ref());

                titles.into_iter().map(TitleCard::from).collect()
            });

            if titles.is_empty() {
                empty_state(ui, theme);
                return;
            }

            let pressed = paged::tile_grid(ui, svc, theme, titles, GridStyle::default());
            action = pressed.map(Tiled::open);
        });

        action
    }

    fn pick_list(&mut self, list: LibraryList) {
        self.list = list;
        self.titles.forget();
    }

    fn pick_filter(&mut self, filter: Option<ListFilter>) {
        self.filter = filter;
        self.tabs.forget();
        self.titles.forget();
    }

    /// The chip of a plugin goes away with the last of its cards, and there would be no way to turn it off.
    fn leave_lost_plugin(&mut self, library: &Library) {
        let Some(ListFilter::Plugin(plugin)) = &self.filter else { return };

        let tabs = self.tabs.get(library, |library| Tabs::new(library, self.filter.as_ref()));

        if !tabs.plugins.contains(plugin) {
            self.pick_filter(None);
        }
    }
}

fn list_tabs(
    ui: &mut Ui,
    theme: &Theme,
    current: LibraryList,
    counts: &[usize; LibraryList::ALL.len()],
) -> Option<LibraryList> {
    let mut picked = None;
    chips::row(ui, |ui| {
        for (list, count) in LibraryList::ALL.into_iter().zip(counts) {
            let icon = lists::list_icon(list);
            let label = format!("{} {count}", crate::i18n::library_list_label(list));
            let pad_y = button::icon_label_pad_y(ui, theme, icon, button::CHIP_H);
            let opts = Opts::chip(list == current).pad_y(pad_y);

            if button::icon_label(ui, theme, icon, &label, opts) {
                picked = Some(list);
            }
        }
    });

    picked
}

/// The sections of the app, then the `plugins` that have something in the lists.
fn filter_tabs(
    ui: &mut Ui,
    theme: &Theme,
    current: Option<&ListFilter>,
    plugins: &[PluginId],
    known: &Plugins,
) -> Option<FilterPick> {
    let mut picked = None;
    chips::row(ui, |ui| {
        if chips::chip(ui, theme, t!("library.all").as_ref(), current.is_none()) {
            picked = Some(FilterPick::All);
        }

        for section in Section::ALL {
            let label = crate::i18n::section_title(section);
            let is_current = matches!(current, Some(ListFilter::Section(current)) if *current == section);
            if chips::chip(ui, theme, label.as_ref(), is_current) {
                picked = Some(FilterPick::Only(ListFilter::Section(section)));
            }
        }

        for plugin in plugins {
            // Nobody knows the name of a plugin that was removed.
            let name = known.name(plugin).unwrap_or(plugin.as_str());
            let is_current = matches!(current, Some(ListFilter::Plugin(current)) if current == plugin);
            if plugin_chip(ui, theme, name, is_current) {
                picked = Some(FilterPick::Only(ListFilter::Plugin(plugin.clone())));
            }
        }
    });

    picked
}

/// As tall as the text chips beside it: the icon, which is taller than the text, goes into the padding.
fn plugin_chip(ui: &mut Ui, theme: &Theme, name: &str, is_current: bool) -> bool {
    let row_h = ui.ctx().fonts_mut(|fonts| fonts.row_height(&theme.ui_font(theme.text_body)));
    let text_h = row_h.round_to_pixels(ui.pixels_per_point());
    let size = vec2(button::CHIP_MIN_W, text_h + 2.0 * button::PAD_Y);
    let opts = Opts { min_size: size, pad_y: 0.0, max_label_w: PLUGIN_NAME_W, ..Opts::chip(is_current) };

    button::icon_label(ui, theme, PLUGIN_ICON, name, opts)
}

fn empty_state(ui: &mut Ui, theme: &Theme) {
    let hint = t!("library.empty_hint");
    widgets::empty_page(ui, theme, t!("catalog.empty").as_ref(), Some(hint.as_ref()));
}
