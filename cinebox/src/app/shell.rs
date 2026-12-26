//! The window around the screens: title bar, side menu, backdrop and margins.

use cinebox_core::tmdb_image_url;
use cinebox_player::VideoOutput;
use egui::{CentralPanel, Color32, Context, Frame, Margin, Rect, Ui, UiBuilder, pos2};

use super::App;
use super::nav::{MediaRef, NavAction, Screen};
use crate::platform::{self, Compact, Profile};
use crate::services::Services;
use crate::services::images::ImageSlot;
use crate::theme::{self, Theme};
use crate::widgets::focus::{self, Reach};
use crate::widgets::rail::{self, BackButton, Rail, SettingsButton};
use crate::widgets::{backdrop, chrome, compact_nav};

/// Navigation the window asked for this frame.
pub(super) struct WindowActions {
    /// From the title bar, the side menu or the settings panel.
    pub chrome: Option<NavAction>,
    pub screen: Option<NavAction>,
}

/// Where the screen was laid out and what it asked for.
struct Content {
    rect: Rect,
    action: Option<NavAction>,
}

/// A phone page's distance from the window's sides and bottom, in points.
#[derive(Debug, Clone, Copy)]
struct PageInset {
    left: f32,
    right: f32,
    bottom: f32,
}

impl App {
    pub(super) fn show_window(&mut self, ui: &mut Ui, theme: &Theme) -> WindowActions {
        let screen = self.nav.current();
        let on_player = screen.is_player();
        let profile = platform::profile(ui.ctx());
        let is_video_only = on_player && self.player.fills_screen(profile);
        let is_edge_to_edge = on_player && self.player.is_fullscreen();
        let has_window_frame = profile.is_desktop_window() && !is_edge_to_edge;
        let outline = if profile.is_desktop_window() { 1.0 } else { 0.0 };

        let mut actions = WindowActions { chrome: None, screen: None };

        let fill = self.page_fill(on_player);
        CentralPanel::default().frame(Frame::new().fill(fill)).show(ui, |ui| {
            self.paint_backdrop(ui);
            let with_rail = has_navigation(screen, profile);

            // Inside the window outline, starting at the title bar's bottom edge.
            let window = ui.max_rect();
            let bar_h = chrome::bar_height(ui.ctx(), theme);
            let rail_body = Rect::from_min_max(
                pos2(window.left() + outline, window.top() + bar_h),
                pos2(window.right(), window.bottom() - outline),
            );

            let header = if is_video_only {
                None
            } else {
                let is_settings_open = self.settings_screen.is_open();
                let bar = chrome::Header { has_settings: profile.is_handheld() || on_player, is_settings_open };
                chrome::header(ui, theme, bar, &mut self.search_bar)
            };

            let rail = if with_rail { navigation(ui, rail_body, theme, self.rail(profile)) } else { None };
            let content = self.content(ui, screen, theme, with_rail);

            focus::set_content(ui.ctx(), content.rect);
            if has_window_frame {
                chrome::resize_edges(ui, theme);
                chrome::window_outline(ui, theme);
            }

            let settings = self.settings_screen.ui(ui, &mut self.services, theme);

            actions = WindowActions { chrome: settings.or(rail).or(header), screen: content.action };
        });

        actions
    }

    /// The side menu for the current screen.
    fn rail(&self, profile: Profile) -> Rail {
        let screen = self.nav.current();
        let has_own_chips = screen.is_browse() && !matches!(screen, Screen::PluginSection { .. });

        let back = match (profile.has_system_back(), self.nav.is_root()) {
            (true, _) => BackButton::Absent,
            (false, true) => BackButton::Idle,
            (false, false) => BackButton::Ready,
        };

        let settings = match (profile.is_handheld(), self.settings_screen.is_open()) {
            (true, _) => SettingsButton::Absent,
            (false, true) => SettingsButton::Open,
            (false, false) => SettingsButton::Closed,
        };

        Rail {
            active: screen.rail_entry(),
            origin: self.nav.rail_origin(),
            // The app's own rows are beside the chips that its own pages begin with. Elsewhere the cone would lead into
            // the middle of a row of cards, or to the title bar.
            reach: if has_own_chips { Reach::Cone } else { Reach::Level },
            back,
            settings,
        }
    }

    /// The current screen inside the page margins.
    fn content(&mut self, ui: &mut Ui, screen: Screen, theme: &Theme, with_rail: bool) -> Content {
        let Some(compact) = platform::compact(ui.ctx()) else {
            let margin = content_margin(ui.ctx(), screen, theme, with_rail);
            let content = Frame::new().inner_margin(margin).show(ui, |ui| screen_ui(self, ui, screen, theme));

            return Content { rect: content.response.rect - margin, action: content.inner };
        };

        // The keyboard can cover more than an egui `Margin` holds, so the page is cut to size instead.
        let inset = compact_inset(ui.ctx(), screen, compact, with_rail);
        let available = ui.available_rect_before_wrap();
        let min = pos2(available.left() + inset.left, available.top());
        let max = pos2(available.right() - inset.right, available.bottom() - inset.bottom);
        let rect = Rect::from_min_max(min, max);
        let action = ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| screen_ui(self, ui, screen, theme)).inner;

        Content { rect, action }
    }

    /// Over a video layer the player paints its own background around the picture.
    fn page_fill(&self, on_player: bool) -> Color32 {
        if !on_player {
            return self.theme.page_bg;
        }

        if video_underlay(&self.services) {
            return Color32::TRANSPARENT;
        }

        self.theme.video_bg
    }

    fn paint_backdrop(&mut self, ui: &mut Ui) {
        let url = match self.nav.current() {
            Screen::Media { .. } | Screen::Torrents { .. } | Screen::Source { .. } => {
                self.media.ready().and_then(|d| tmdb_image_url(d.backdrop_path.as_deref(), "w1280"))
            }
            Screen::Home
            | Screen::Section { .. }
            | Screen::PluginSection { .. }
            | Screen::Category { .. }
            | Screen::Discover { .. }
            | Screen::Library
            | Screen::Search
            | Screen::Person { .. }
            | Screen::Player { .. }
            | Screen::PluginPage { .. }
            | Screen::PluginSource { .. }
            | Screen::PluginPlayer { .. } => None,
        };

        let Some(url) = url else {
            return;
        };

        if let ImageSlot::Ready(tex) = self.services.images.backdrop(Some(&url)) {
            backdrop::paint(ui, tex, &self.theme);
        }
    }
}

fn content_margin(ctx: &Context, screen: Screen, theme: &Theme, with_rail: bool) -> Margin {
    let pad = theme::round_i8(theme.pad);
    let edge = platform::edge_inset(ctx);
    let left = if with_rail { theme::round_i8(rail::collapsed_width(ctx) + theme.pad) } else { pad + edge.left };
    let right = pad + edge.right;

    match screen {
        Screen::Player { .. } | Screen::PluginPlayer { .. } => Margin::ZERO,
        Screen::Home => Margin { left, right, top: 0, bottom: pad + edge.bottom },
        Screen::Section { .. }
        | Screen::PluginSection { .. }
        | Screen::Category { .. }
        | Screen::Discover { .. }
        | Screen::Library
        | Screen::Search
        | Screen::Media { .. }
        | Screen::Person { .. }
        | Screen::Torrents { .. }
        | Screen::Source { .. }
        | Screen::PluginPage { .. }
        | Screen::PluginSource { .. } => Margin { left, right, top: 0, bottom: edge.bottom },
    }
}

/// The TV and the desktop have the side menu everywhere but in the player. In hand the page of a title takes the whole
/// screen.
fn has_navigation(screen: Screen, profile: Profile) -> bool {
    !screen.is_player() && (screen.is_browse() || !profile.is_handheld())
}

/// The TV and desktop side rail, or on a phone its bottom bar or slim rail.
fn navigation(ui: &Ui, body: Rect, theme: &Theme, rail: Rail) -> Option<NavAction> {
    let entry = match platform::compact(ui.ctx()) {
        None => return rail::show(ui, body, theme, rail),
        Some(Compact::Narrow) => compact_nav::bottom_bar(ui, theme, rail.active),
        Some(Compact::Short) => compact_nav::slim_rail(ui, body, theme, rail.active),
    };

    entry.map(NavAction::OpenRail)
}

/// A phone's page keeps the small side padding, clears the slim rail or the
/// bottom bar, and ends above the keyboard so a focused field scrolls into view.
fn compact_inset(ctx: &Context, screen: Screen, compact: Compact, with_rail: bool) -> PageInset {
    if screen.is_player() {
        return PageInset { left: 0.0, right: 0.0, bottom: 0.0 };
    }

    let edge = platform::edge_inset(ctx);
    let pad = chrome::COMPACT_PAD;
    let has_slim_rail = with_rail && compact == Compact::Short;
    let has_bottom_bar = with_rail && compact == Compact::Narrow;
    let left = if has_slim_rail { compact_nav::slim_width(ctx) + pad } else { edge.leftf() + pad };
    let navigation = if has_bottom_bar { compact_nav::bar_reserve(ctx) } else { edge.bottomf() };

    PageInset { left, right: edge.rightf() + pad, bottom: navigation.max(platform::keyboard_inset(ctx)) }
}

fn screen_ui(app: &mut App, ui: &mut Ui, screen: Screen, theme: &Theme) -> Option<NavAction> {
    // Under the player the page stays as it was, open file list included.
    let on_player = screen.is_player();
    let keeps_torrents = on_player || matches!(screen, Screen::Torrents { .. });
    if !keeps_torrents {
        app.torrents.hide();
    }

    let is_source_kept = on_player || matches!(screen, Screen::Source { .. } | Screen::PluginSource { .. });
    if !is_source_kept {
        app.source.hide();
    }

    if !matches!(screen, Screen::PluginSection { .. }) {
        app.plugin_section.hide();
    }

    match screen {
        Screen::Home => app.home.ui(ui, &mut app.services, theme),
        Screen::Section { section } => app.section.ui(ui, &mut app.services, theme, section),
        Screen::PluginSection { page } => {
            let section = app.pages.section(page)?;
            app.plugin_section.ui(ui, &app.services, theme, section)
        }
        Screen::Category { id } => app.category.ui(ui, &mut app.services, theme, id),
        Screen::Discover { section } => app.discover.ui(ui, &mut app.services, theme, section),
        Screen::Library => app.library.ui(ui, &app.services, theme),
        Screen::Search => app.search.ui(ui, &mut app.services, theme),
        Screen::Media { kind, id } => app.media.ui(ui, &mut app.services, theme, MediaRef { kind, id }),
        Screen::Person { id } => app.person.ui(ui, &mut app.services, theme, id),
        Screen::Torrents { kind, id } => {
            let nav = app.torrents.ui(ui, &mut app.services, theme, MediaRef { kind, id });
            if app.torrents.intro_animating(ui.input(|i| i.time)) {
                ui.ctx().request_repaint();
            }
            nav
        }
        Screen::PluginPage { page } => {
            let card = app.pages.card(page)?;
            app.plugin_page.ui(ui, &mut app.services, theme, card)
        }
        Screen::Source { .. } | Screen::PluginSource { .. } => {
            let nav = app.source.ui(ui, &mut app.services, theme);

            if app.source.intro_animating(ui.input(|input| input.time)) {
                ui.ctx().request_repaint();
            }

            nav
        }
        Screen::Player { .. } | Screen::PluginPlayer { .. } => app.player.ui(ui, &mut app.services, theme),
    }
}

fn video_underlay(svc: &Services) -> bool {
    let output = svc.player.as_ref().map(|player| player.output());
    output == Some(VideoOutput::Underlay)
}
