//! The page of a card that only its plugin knows.

use cinebox_plugins::CardShape;
use egui::{Id, Rect, Response, Ui, vec2};
use egui_material_icons::icons::ICON_SETTINGS;
use rust_i18n::t;

use super::hero::{
    self, ButtonFace, HERO_TAGLINE_SIZE, HERO_TOP, Hero, Intro, ListsMenu, MIN_META_GAP, NARROW_BUTTON_GAP, NARROW_GAP,
    PageLayout, WATCH_BTN_SIZE,
};
use super::source_popup::{PickedSource, SourcePopup, picked_action};
use crate::app::nav::{NavAction, SettingsPage};
use crate::platform::Compact;
use crate::screens::play::WatchCard;
use crate::services::Services;
use crate::services::plugins::{Basis, Obstacle, Plugins};
use crate::theme::Theme;
use crate::title::{PluginCard, TitleId, TitleRef};
use crate::widgets::page_state::fix_label;
use crate::widgets::{focus, text};

#[derive(Debug, Default)]
pub(crate) struct PluginPageScreen {
    /// The card on the page.
    shown: Option<TitleId>,
    intro: Intro,
    sources: SourcePopup,
    /// Where the lists button is while its menu is open.
    lists_anchor: Option<Rect>,
}

#[derive(Clone, Copy)]
struct PageView<'a> {
    svc: &'a Services,
    theme: &'a Theme,
    card: &'a PluginCard,
    /// Why there is no Watch button.
    obstacle: Option<Obstacle>,
    layout: PageLayout,
}

/// Watch or what stands in for it, and the lists.
struct Buttons {
    main: Response,
    lists: Response,
}

/// What the main button does.
#[derive(Debug, Clone, Copy)]
enum MainPress {
    Watch,
    /// Opens the settings of the plugins, where what stands in the way can be changed.
    Settings,
}

/// What the page asked for this frame.
#[derive(Debug, Default)]
struct PageOut {
    main: Option<MainPress>,
    is_lists_pressed: bool,
    watch_button: Option<Id>,
    lists_button: Option<Rect>,
}

impl PluginPageScreen {
    /// A card was opened, maybe the same as before.
    pub(crate) fn seed(&mut self, card: &PluginCard) {
        self.show(card);
        self.intro = Intro::from_tile();
    }

    /// Puts `card` on the page in place of another.
    fn show(&mut self, card: &PluginCard) {
        self.shown = Some(TitleId::from(TitleRef::from(card)));
        self.intro.is_scroll_reset = true;
        self.lists_anchor = None;
        self.sources.close();
    }

    pub(crate) fn back_from_releases(&mut self) {
        self.intro.back_from_releases();
    }

    pub(crate) fn has_open_lists(&self) -> bool {
        self.lists_anchor.is_some()
    }

    /// Closes what is open over the page. `false` when nothing is.
    pub(crate) fn on_back(&mut self) -> bool {
        if self.sources.close() {
            return true;
        }

        self.lists_anchor.take().is_some()
    }

    pub(crate) fn ui(
        &mut self,
        ui: &mut Ui,
        svc: &mut Services,
        theme: &Theme,
        card: &PluginCard,
    ) -> Option<NavAction> {
        // Back may lead to a card that was opened before the last one.
        if self.shown.as_ref().map(TitleRef::from) != Some(TitleRef::from(card)) {
            self.show(card);
        }

        let layout = self.intro.layout(ui, theme);
        let obstacle = obstacle(&svc.plugins, card);
        let out = page(ui, PageView { svc, theme, card, obstacle, layout });
        self.intro.is_scroll_reset = false;

        let anchor = &mut self.lists_anchor;
        let menu = ListsMenu { anchor, button: out.lists_button, is_toggled: out.is_lists_pressed };
        menu.show(ui, svc, theme, || Some(WatchCard::Plugin(Box::new(card.clone()))));

        match out.main {
            Some(MainPress::Watch) => return self.watch(svc, card),
            Some(MainPress::Settings) => return Some(NavAction::OpenSettingsAt(SettingsPage::Plugins)),
            None => {}
        }

        let pick = self.sources.show(ui.ctx(), svc, theme)?;

        Some(picked_action(ui.ctx(), pick, out.watch_button))
    }

    /// `None` when the viewer is asked to choose a source first.
    fn watch(&mut self, svc: &Services, card: &PluginCard) -> Option<NavAction> {
        if can_play(&svc.plugins, card) {
            return Some(NavAction::OpenCard { plugin: card.plugin.clone(), card: Box::new(card.to_card()) });
        }

        let entries = svc.plugins.sources_of(&card.plugin);
        if let [entry] = entries.as_slice() {
            let only = PickedSource { entry: entry.clone(), found: None, basis: Basis::default() };
            return Some(NavAction::WatchSource(Box::new(only)));
        }

        self.sources.open(svc, card);

        None
    }
}

/// The card plays by itself, and its plugin is there for it.
fn can_play(plugins: &Plugins, card: &PluginCard) -> bool {
    plugins.playable(&card.plugin, card.origin, card.play.as_ref()).is_some()
}

fn obstacle(plugins: &Plugins, card: &PluginCard) -> Option<Obstacle> {
    let obstacle = plugins.obstacle(&card.plugin)?;

    (!can_play(plugins, card)).then_some(obstacle)
}

fn obstacle_text(ui: &mut Ui, theme: &Theme, obstacle: Obstacle) {
    let told = match obstacle {
        Obstacle::NotInstalled => t!("card.not_installed"),
        Obstacle::TurnedOff => t!("error.plugin_off"),
        Obstacle::NoSources => t!("card.no_sources"),
    };

    ui.label(text::plain(told, theme.text_section, theme.muted_bright));
}

/// Watch, or the way to the settings of the plugins when something stands in the way.
fn main_button(ui: &mut Ui, theme: &Theme, obstacle: Option<Obstacle>) -> Response {
    let label = match obstacle {
        None => return hero::watch_button(ui, theme),
        // It has no settings of its own.
        Some(Obstacle::NotInstalled) => t!("common.open_settings").into_owned(),
        Some(Obstacle::TurnedOff | Obstacle::NoSources) => fix_label(SettingsPage::Plugins),
    };

    let face = ButtonFace { icon: ICON_SETTINGS, label: &label, tint: theme.title, is_selected: false };

    hero::labeled_button(ui, theme, &face)
}

impl PageOut {
    fn new(ui: &Ui, view: PageView<'_>, buttons: &Buttons) -> Self {
        let Buttons { main, lists } = buttons;
        let (press, watch_button) = match view.obstacle {
            None => (MainPress::Watch, Some(main.id)),
            Some(_) => (MainPress::Settings, None),
        };

        // Coming from the bar above, the D-pad lands on the first one.
        focus::group(ui.ctx(), vec![main.id, lists.id], main.id);

        Self {
            main: main.clicked().then_some(press),
            is_lists_pressed: lists.clicked(),
            watch_button,
            lists_button: Some(lists.rect),
        }
    }
}

fn hero_buttons(ui: &mut Ui, view: PageView<'_>) -> PageOut {
    let PageView { svc, theme, card, obstacle, .. } = view;
    let mark = svc.library_mark(card);

    let buttons = hero::button_row(ui, |ui| {
        let main = main_button(ui, theme, obstacle);
        let lists = hero::lists_button(ui, theme, mark);

        Buttons { main, lists }
    });

    PageOut::new(ui, view, &buttons)
}

/// Each across the page.
fn narrow_buttons(ui: &mut Ui, view: PageView<'_>) -> PageOut {
    let PageView { svc, theme, card, obstacle, .. } = view;
    let mark = svc.library_mark(card);
    let size = vec2(ui.available_width(), WATCH_BTN_SIZE.y);

    let main = hero::stretched(ui, size, |ui| main_button(ui, theme, obstacle));
    ui.add_space(NARROW_BUTTON_GAP);
    let lists = hero::labeled_lists_button(ui, theme, size, mark);

    PageOut::new(ui, view, &Buttons { main, lists })
}

/// The page of an upright phone.
fn narrow_page(ui: &mut Ui, view: PageView<'_>, hero: &Hero<'_>) -> PageOut {
    let PageView { svc, theme, card, obstacle, .. } = view;
    ui.add_space(NARROW_BUTTON_GAP);

    match card.shape {
        CardShape::Poster | CardShape::Square => hero.show_narrow(ui, svc, theme, |_| {}),
        CardShape::Wide => hero.show_stacked(ui, svc, theme),
    }

    if let Some(note) = card.note.as_deref() {
        ui.add_space(NARROW_BUTTON_GAP);
        ui.label(text::plain(note, theme.text_label, theme.title));
    }

    if let Some(obstacle) = obstacle {
        ui.add_space(NARROW_BUTTON_GAP);
        obstacle_text(ui, theme, obstacle);
    }

    ui.add_space(NARROW_GAP);

    narrow_buttons(ui, view)
}

/// The page of everything else.
fn wide_page(ui: &mut Ui, view: PageView<'_>, hero: &Hero<'_>) -> PageOut {
    let PageView { svc, theme, card, obstacle, .. } = view;
    ui.add_space(HERO_TOP);

    hero.show(ui, svc, theme, |ui, col_top| {
        if let Some(note) = card.note.as_deref() {
            ui.label(text::plain(note, HERO_TAGLINE_SIZE, theme.title));
        }

        if let Some(obstacle) = obstacle {
            ui.add_space(MIN_META_GAP);
            obstacle_text(ui, theme, obstacle);
        }

        hero::room_above_buttons(ui, col_top + hero.picture_size().y);

        hero_buttons(ui, view)
    })
}

fn page(ui: &mut Ui, view: PageView<'_>) -> PageOut {
    let PageView { card, layout, .. } = view;
    let id = TitleRef::from(card);
    let (poster, shape) = (card.poster(), card.shape);
    let hero = Hero { id, poster, shape, title: &card.title, head: "", sizes: layout.sizes };
    let mut out = PageOut::default();

    hero::scroll_page(ui, id, layout.is_scroll_reset, |ui| {
        out = match layout.compact {
            Some(Compact::Narrow) => narrow_page(ui, view, &hero),
            Some(Compact::Short) | None => wide_page(ui, view, &hero),
        };

        // Or the ring around the last button would be cut off.
        ui.add_space(NARROW_GAP);
    });

    out
}
