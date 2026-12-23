//! What a [`NavAction`] does to the screen stack, and where Back leads.

use egui::{Context, Key, Ui};
use tracing::error;

use super::App;
use super::nav::{MediaRef, NavAction, RailEntry, Screen};
use crate::platform;
use crate::screens::player::Played;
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
            NavAction::OpenRail(entry) => {
                let screen = match entry {
                    RailEntry::Home => Screen::Home,
                    RailEntry::Section(section) => Screen::Section { section },
                    RailEntry::Library => Screen::Library,
                };
                self.nav.switch_top(screen);
            }
            NavAction::OpenCategory { id, items } => {
                self.nav.push(Screen::Category { id });
                self.category.seed(id, items);
            }
            NavAction::OpenDiscover { section, filters } => {
                self.nav.push(Screen::Discover { section });
                self.discover.seed(section, filters);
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
                if !matches!(self.nav.current(), Screen::Search) {
                    self.nav.push(Screen::Search);
                }
            }
            NavAction::OpenMedia { item } => {
                self.nav.push(Screen::Media { kind: item.kind, id: item.id });
                self.media.seed(item);
            }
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
                self.nav.push(Screen::Torrents { kind, id });
            }
            NavAction::WatchSource(picked) => {
                let Screen::Media { kind, id } = self.nav.current() else { return };

                let Some(details) = self.media.ready() else { return };

                self.source.open(details, *picked);
                self.nav.push(Screen::Source { kind, id });
            }
        }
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

        let is_on_source = matches!(self.nav.current(), Screen::Source { .. });
        if is_on_source && self.source.on_back() {
            return;
        }

        if !is_on_source && self.torrents.on_back(now) {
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

        let leaving_torrents = matches!(self.nav.current(), Screen::Torrents { .. });
        self.nav.pop();

        if leaving_torrents || is_on_source {
            self.media.back_from_torrents();
        }
    }

    fn after_playback(&mut self, played: Option<Played>) {
        match self.nav.current() {
            Screen::Torrents { .. } => self.torrents.after_playback(&self.services, played),
            Screen::Source { .. } => self.source.after_playback(played),
            Screen::Home
            | Screen::Section { .. }
            | Screen::Category { .. }
            | Screen::Discover { .. }
            | Screen::Library
            | Screen::Search
            | Screen::Media { .. }
            | Screen::Person { .. }
            | Screen::Player { .. } => {}
        }
    }

    /// Goes back from a page whose plugin the user removed or turned off, or that another title replaced.
    pub(super) fn leave_lost_source(&mut self, now: f64, ctx: &Context) {
        let Screen::Source { kind, id } = self.nav.current() else { return };

        // Back would close the drawer first.
        if self.settings_screen.is_open() {
            return;
        }

        let opened = self.source.source();
        let has_source = opened.is_some_and(|source| self.services.plugins.has_source(source));
        if has_source && self.source.is_for(MediaRef { kind, id }) {
            return;
        }

        self.apply_nav(NavAction::GoBack, now, ctx);
        // The first Back may only close the files.
        ctx.request_repaint();
    }

    /// Escape (Back on TV) goes back unless something on screen takes it first.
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

        let id = req.card.id;
        let kind = req.card.kind;

        self.player.start(req, &mut self.services, ctx);
        self.nav.mark_focus(focus::mark(ctx));
        self.nav.push(Screen::Player { kind, id });
    }
}

/// On a page opened from the side menu, Back first returns the D-pad to the
/// menu's current item, as Android TV asks of apps with side navigation.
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

    rail::focus(ctx, entry);
    true
}
