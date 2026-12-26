//! Leaving what the user cannot come back to: screens of a plugin that was removed or turned off, and the releases of a
//! title once those of another are open.

use egui::Context;

use super::App;
use crate::app::nav::{MediaRef, RailEntry, Screen};
use crate::app::pages::Pages;
use crate::screens::{SourceScreen, TorrentsScreen};
use crate::services::plugins::Plugins;
use crate::title::TitleRef;
use crate::widgets::{focus, menu};

/// What decides whether a screen is still there.
struct Holdings<'app> {
    plugins: &'app Plugins,
    pages: &'app Pages,
    source: &'app SourceScreen,
    torrents: &'app TorrentsScreen,
}

impl App {
    /// Once a frame. The user goes on from the nearest screen that is left. The page of a card stays, because it says
    /// itself what is wrong and the lists of the user work there, and a video plays on.
    pub(in crate::app) fn leave_lost_screens(&mut self, ctx: &Context) {
        // In the settings a plugin is also turned off only to be turned on again, and what is behind them has to stay.
        if self.settings_screen.is_open() || !self.plugin_watch.has_news(&self.services.plugins) {
            return;
        }

        let before = self.nav.current();
        self.drop_lost_screens();
        self.forget_lost_screens();

        if self.nav.current() == before {
            return;
        }

        self.after_leaving(before);
        focus::return_to(ctx, self.nav.focus_mark());
    }

    /// Wherever in the stack they are. The pages of sources share one state, and so do those of torrents, so one that was
    /// opened later replaces the others, and they are lost too.
    pub(super) fn drop_lost_screens(&mut self) {
        let Self { nav, services, pages, source, torrents, .. } = self;
        let holdings = Holdings { plugins: &services.plugins, pages, source, torrents };

        for lost in nav.drop_lost(|screen| holdings.has_lost(screen)) {
            // It may have been opened from its row in the menu, which is gone with it.
            nav.move_focus(menu::row_id(lost.rail_entry()), menu::row_id(Some(RailEntry::Home)));
        }
    }

    /// Drops what is kept to show them again.
    fn forget_lost_screens(&mut self) {
        let plugins = &self.services.plugins;
        self.plugin_section.forget_lost(plugins);

        if self.source.source().is_some_and(|source| !plugins.has_source(source)) {
            self.source.close();
        }
    }
}

impl Holdings<'_> {
    fn has_lost(&self, screen: Screen) -> bool {
        match screen {
            Screen::PluginSection { page } => {
                let section = self.pages.section(page).and_then(|section| self.plugins.section(section));

                section.is_none()
            }
            Screen::Source { kind, id } => self.has_lost_source(TitleRef::Tmdb { kind, id }),
            Screen::PluginSource { page } => {
                let card = self.pages.card(page);

                card.is_none_or(|card| self.has_lost_source(TitleRef::from(card)))
            }
            Screen::Torrents { kind, id } => !self.torrents.is_for(MediaRef { kind, id }),
            Screen::Home
            | Screen::Section { .. }
            | Screen::Category { .. }
            | Screen::Discover { .. }
            | Screen::Library
            | Screen::Search
            | Screen::Media { .. }
            | Screen::Person { .. }
            | Screen::Player { .. }
            | Screen::PluginPage { .. }
            | Screen::PluginPlayer { .. } => false,
        }
    }

    fn has_lost_source(&self, title: TitleRef<'_>) -> bool {
        let opened = self.source.source().filter(|_| self.source.is_for(title));

        !opened.is_some_and(|source| self.plugins.has_source(source))
    }
}
