//! What a [`NavAction`] does to the screen stack, and where Back leads.

mod cards;
mod lost;

use cinebox_core::CatalogItem;
use egui::{Context, Key, Ui};
use tracing::error;

use super::App;
use super::nav::{NavAction, RailEntry, Screen};
use crate::platform;
use crate::screens::play::{PlayRequest, WatchCard};
use crate::screens::player::Played;
use crate::screens::source_popup::PickedSource;
use crate::services::db_block_on;
use crate::widgets::{focus, rail};

impl App {
    pub(super) fn apply_nav(&mut self, action: NavAction, now: f64, ctx: &Context) {
        let before = self.nav.current();
        self.nav.mark_focus(focus::mark(ctx));
        self.apply_nav_action(action, now, ctx);

        let returned = self.nav.current() != before;
        if returned {
            focus::return_to(ctx, self.nav.focus_mark());
        }
    }

    fn apply_nav_action(&mut self, action: NavAction, now: f64, ctx: &Context) {
        match action {
            NavAction::OpenSettings => self.settings_screen.toggle(now),
            NavAction::OpenSettingsAt(page) => self.settings_screen.open_at(page, now),
            NavAction::OpenOnboarding => {
                self.settings_screen.close(now);
                self.onboarding.open(&self.services, now);
            }
            NavAction::GoBack => self.go_back(now, ctx),
            NavAction::GoForward => self.nav.forward(),
            NavAction::OpenRail(entry) => {
                let screen = match entry {
                    RailEntry::Home => Screen::Home,
                    RailEntry::Section(section) => Screen::Section { section },
                    RailEntry::Library => Screen::Library,
                    RailEntry::Plugin(page) => Screen::PluginSection { page },
                };
                self.nav.switch_top(screen);
            }
            NavAction::OpenCategory { id, items } => {
                self.nav.push(Screen::Category { id });
                self.category.seed(id, items);
            }
            NavAction::OpenDiscover { section, filters, entry } => {
                self.nav.push(Screen::Discover { section });
                self.discover.open(section, filters, entry, now);
            }
            NavAction::OpenLibrary { list } => {
                self.nav.push(Screen::Library);
                self.library.seed(list);
            }
            NavAction::OpenSearch { query } => {
                self.search_bar.remember(&query);
                if let Some(db) = &self.services.db {
                    if let Err(error) = db_block_on(db.record_search(&query)) {
                        error!(%error, "failed to record search");
                    }
                }

                self.search.seed(&query);
                self.nav.push(Screen::Search);
            }
            NavAction::OpenMedia { item } => self.open_media(item),
            NavAction::OpenCard { plugin, card } => self.open_card(plugin, *card, ctx),
            NavAction::OpenPerson { person } => {
                self.nav.push(Screen::Person { id: person.id });
                self.person.seed(person);
            }
            NavAction::WatchTorrents => {
                let Screen::Media { kind, id } = self.nav.current() else {
                    return;
                };
                let Some(details) = self.media.ready() else {
                    return;
                };

                self.torrents.ensure_open(details, &self.services.settings.parser.default_quality);
                self.drop_lost_screens();
                self.nav.push(Screen::Torrents { kind, id });
            }
            NavAction::WatchSource(picked) => self.open_source(*picked),
        }
    }

    fn open_media(&mut self, item: CatalogItem) {
        self.nav.push(Screen::Media { kind: item.kind, id: item.id });
        self.media.seed(item);
    }

    /// The releases that `picked` has of the title whose page is open.
    fn open_source(&mut self, picked: PickedSource) {
        if let Screen::PluginPage { page } = self.nav.current() {
            let Some(card) = self.pages.card(page) else { return };

            self.source.open(card, picked);
            self.drop_lost_screens();
            self.nav.push(Screen::PluginSource { page });
            return;
        }

        let Screen::Media { kind, id } = self.nav.current() else { return };

        let Some(details) = self.media.ready() else { return };

        self.source.open(details, picked);
        self.drop_lost_screens();
        self.nav.push(Screen::Source { kind, id });
    }

    fn go_back(&mut self, now: f64, ctx: &Context) {
        if self.settings_screen.on_back(now) {
            return;
        }

        if self.nav.current().is_player() {
            let played = self.player.stop(&mut self.services, ctx);
            self.nav.pop();
            self.after_playback(played);
            return;
        }

        let on_media = matches!(self.nav.current(), Screen::Media { .. });
        if on_media && self.media.on_back() {
            return;
        }

        let on_discover = matches!(self.nav.current(), Screen::Discover { .. });
        if on_discover && self.discover.on_back(now) {
            return;
        }

        let on_card = matches!(self.nav.current(), Screen::PluginPage { .. });
        if on_card && self.plugin_page.on_back() {
            return;
        }

        let is_on_source = matches!(self.nav.current(), Screen::Source { .. } | Screen::PluginSource { .. });
        if is_on_source && self.source.on_back() {
            return;
        }

        let is_on_torrents = matches!(self.nav.current(), Screen::Torrents { .. });
        if is_on_torrents && self.torrents.on_back(now) {
            return;
        }

        if back_to_rail(ctx, self.nav.current()) {
            return;
        }

        let system_back = platform::profile(ctx).has_system_back();
        if self.nav.is_root() && system_back {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        let left = self.nav.current();
        self.nav.pop();
        self.after_leaving(left);
    }

    /// The page of the title comes back from its releases the way it went.
    fn after_leaving(&mut self, left: Screen) {
        if matches!(left, Screen::Torrents { .. } | Screen::Source { .. }) {
            self.media.back_from_torrents();
        }

        if matches!(left, Screen::PluginSource { .. }) {
            self.plugin_page.back_from_releases();
        }
    }

    fn after_playback(&mut self, played: Option<Played>) {
        match self.nav.current() {
            Screen::Torrents { .. } => self.torrents.after_playback(&self.services, played),
            Screen::Source { .. } | Screen::PluginSource { .. } => self.source.after_playback(played),
            Screen::Home
            | Screen::Section { .. }
            | Screen::PluginSection { .. }
            | Screen::Category { .. }
            | Screen::Discover { .. }
            | Screen::Library
            | Screen::Search
            | Screen::Media { .. }
            | Screen::Person { .. }
            | Screen::PluginPage { .. }
            | Screen::Player { .. }
            | Screen::PluginPlayer { .. } => {}
        }
    }

    /// Does nothing over what Back would close first, for that belongs to the page it was opened on.
    pub(super) fn step_forward(&mut self, ctx: &Context) {
        if self.is_page_covered(ctx) {
            return;
        }

        self.apply_nav(NavAction::GoForward, ctx.input(|input| input.time), ctx);
    }

    fn is_page_covered(&self, ctx: &Context) -> bool {
        let has_dialog = ctx.memory(|memory| memory.top_modal_layer().is_some());
        let has_popup = egui::Popup::is_any_open(ctx) || ctx.text_edit_focused();
        let has_panel = self.onboarding.is_open() || self.settings_screen.is_open();

        if has_dialog || has_popup || has_panel {
            return true;
        }

        match self.nav.current() {
            Screen::Player { .. } | Screen::PluginPlayer { .. } => true,
            Screen::Discover { .. } => self.discover.has_open_filters(),
            Screen::Torrents { .. } => self.torrents.has_open_filters(),
            Screen::Media { .. } => self.media.has_open_lists(),
            Screen::PluginPage { .. } => self.plugin_page.has_open_lists(),
            Screen::Home
            | Screen::Section { .. }
            | Screen::PluginSection { .. }
            | Screen::Category { .. }
            | Screen::Library
            | Screen::Search
            | Screen::Person { .. }
            | Screen::Source { .. }
            | Screen::PluginSource { .. } => false,
        }
    }

    /// Escape (Back on TV and on a mouse) goes back unless something on screen takes it first.
    pub(super) fn back_on_escape(&mut self, ui: &Ui) -> Option<NavAction> {
        let escape = ui.input(|i| i.key_pressed(Key::Escape));

        // The wizard is dismissed with its own "Set up later" button only.
        if !escape || self.onboarding.is_open() {
            return None;
        }

        let ctx = ui.ctx();
        let on_player = self.nav.current().is_player();

        // Escape closes an open dropdown; on TV, Back while typing only leaves the field.
        let popup_consumed = egui::Popup::is_any_open(ctx);
        let field_consumed = platform::profile(ctx).is_directional() && focus::was_editing(ctx);
        let search_consumed = self.search_bar.consume_escape(ctx);
        let player_consumed = on_player && self.player.consume_escape(ctx);
        let consumed = popup_consumed || field_consumed || search_consumed || player_consumed;

        (!consumed).then_some(NavAction::GoBack)
    }

    pub(super) fn take_pending_play(&mut self, ctx: &Context) {
        let req = self.torrents.take_play().or_else(|| self.source.take_play()).or_else(|| self.media.take_play());
        let Some(req) = req else {
            return;
        };

        self.play(req, ctx);
    }

    /// Opens the player over the current screen, where Back returns.
    fn play(&mut self, request: PlayRequest, ctx: &Context) {
        let screen = match &request.card {
            WatchCard::Tmdb { item, .. } => Screen::Player { kind: item.kind, id: item.id },
            WatchCard::Plugin(card) => Screen::PluginPlayer { page: self.pages.number_card(card.as_ref().clone()) },
        };

        self.player.start(request, &mut self.services, ctx);
        self.nav.mark_focus(focus::mark(ctx));
        self.nav.push(screen);
    }
}

/// On a page opened from the side menu, Back first returns the D-pad to the
/// menu's current item, as Android TV asks of apps with side navigation. `false`
/// also when the menu has no such item any more: Back then leaves the page.
pub(crate) fn back_to_rail(ctx: &Context, screen: Screen) -> bool {
    if !platform::profile(ctx).is_directional() {
        return false;
    }

    if !screen.is_rail_destination() {
        return false;
    }

    if rail::had_focus(ctx) {
        return false;
    }

    let Some(entry) = screen.rail_entry() else {
        return false;
    };

    rail::focus(ctx, entry)
}
