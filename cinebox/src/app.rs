//! Thin dispatcher: navigation + shared services. Screens own their state.

mod boot;
mod device;
pub(crate) mod nav;
pub(crate) mod pages;
pub(crate) mod routing;
mod shell;
mod tmdb;

use std::time::Duration;

use crate::platform::{self, DeviceEvent, Host};
use crate::screens::{
    CategoryScreen, DiscoverScreen, HomeScreen, LibraryScreen, MediaScreen, OnboardingScreen, PersonScreen,
    PlayerScreen, PluginPageScreen, PluginSectionScreen, SearchScreen, SectionScreen, SettingsScreen, SourceScreen,
    TorrentsScreen,
};
use crate::services::Services;
use crate::services::jobs;
use crate::services::plugins::Watch;
use crate::theme::Theme;
use crate::widgets::search::SearchBar;
use crate::widgets::{chrome, focus, menu};

use nav::{Nav, Screen};
use pages::Pages;
use tmdb::TmdbView;

pub(crate) struct App {
    nav: Nav,
    pages: Pages,
    theme: Theme,
    services: Services,
    last_tmdb: TmdbView,
    home: HomeScreen,
    section: SectionScreen,
    plugin_section: PluginSectionScreen,
    category: CategoryScreen,
    discover: DiscoverScreen,
    library: LibraryScreen,
    search: SearchScreen,
    search_bar: SearchBar,
    settings_screen: SettingsScreen,
    onboarding: OnboardingScreen,
    media: MediaScreen,
    person: PersonScreen,
    torrents: TorrentsScreen,
    plugin_page: PluginPageScreen,
    source: SourceScreen,
    player: PlayerScreen,
    /// For the screens in `nav`.
    plugin_watch: Watch,
    /// The window had focus last frame (see `pause_in_background`).
    foreground: bool,
    /// Taken from the device before the frame, acted on in `logic`.
    device_events: Vec<DeviceEvent>,
    /// Home was on screen last frame: a TorrServer sync starts on entering it.
    was_home: bool,
}

impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>, host: Host) -> Self {
        let platform_player = host.player.clone();
        let theme = prepare(&cc.egui_ctx, host);

        let player = platform_player.or_else(|| boot::attach_mpv(cc));
        if let Some(player) = &player {
            let ctx = cc.egui_ctx.clone();
            player.on_change(Box::new(move || ctx.request_repaint()));
        }

        Self::with_services(&cc.egui_ctx, theme, Services::boot(player))
    }

    /// The app on `host` with services made elsewhere: no settings file, database or player of its own.
    #[cfg(test)]
    pub(crate) fn for_tests(ctx: &egui::Context, host: Host, services: Services) -> Self {
        let theme = prepare(ctx, host);

        Self::with_services(ctx, theme, services)
    }

    #[cfg(test)]
    pub(crate) fn services_mut(&mut self) -> &mut Services {
        &mut self.services
    }

    #[cfg(test)]
    pub(crate) fn screen(&self) -> Screen {
        self.nav.current()
    }

    /// Does what a screen asks for, as at the end of a frame.
    #[cfg(test)]
    pub(crate) fn act(&mut self, action: nav::NavAction, ctx: &egui::Context) {
        self.apply_nav(action, ctx.input(|input| input.time), ctx);
    }

    /// Home reads its shelves again, as after a change of TMDB settings.
    #[cfg(test)]
    pub(crate) fn reload_home(&mut self) {
        self.home.refresh();
    }

    fn with_services(ctx: &egui::Context, theme: Theme, mut services: Services) -> Self {
        let first_run = !services.settings.general.onboarded;
        if first_run {
            boot::adopt_system_language(&mut services);
        }

        let last_tmdb = TmdbView::from_settings(&services.settings);
        crate::i18n::apply(services.settings.general.language);

        let now = ctx.input(|i| i.time);
        services.announce_boot_problems(now);

        let mut onboarding = OnboardingScreen::default();
        if first_run {
            onboarding.open(&services, now);
        }
        let search_bar = SearchBar::with_history(boot::load_search_history(&services));

        Self {
            nav: Nav::new(),
            pages: Pages::default(),
            theme,
            services,
            last_tmdb,
            home: HomeScreen::default(),
            section: SectionScreen::default(),
            plugin_section: PluginSectionScreen::default(),
            category: CategoryScreen::default(),
            discover: DiscoverScreen::default(),
            library: LibraryScreen::default(),
            search: SearchScreen::default(),
            search_bar,
            settings_screen: SettingsScreen::default(),
            onboarding,
            media: MediaScreen::default(),
            person: PersonScreen::default(),
            torrents: TorrentsScreen::default(),
            plugin_page: PluginPageScreen::default(),
            source: SourceScreen::default(),
            player: PlayerScreen::default(),
            plugin_watch: Watch::default(),
            foreground: true,
            device_events: Vec::new(),
            was_home: false,
        }
    }

    /// A sync with TorrServer starts on every entry to home, the first frame included, and its result is
    /// taken in on whatever screen it finishes.
    fn sync_torrserver(&mut self, ctx: &egui::Context) {
        self.services.poll_torrserver_sync();

        let is_home = matches!(self.nav.current(), Screen::Home);
        let is_entering = is_home && !self.was_home;
        self.was_home = is_home;

        if is_entering {
            self.services.start_torrserver_sync(ctx.input(|i| i.time));
        }
    }

    fn look_after_plugins(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);

        self.services.plugins.poll(&self.services.settings);
        self.services.poll_kept_cards();

        if self.services.plugins.refresh_sections() {
            menu::list_plugins(ctx, self.services.plugins.sections(), &mut self.pages);
        }

        self.services.images.follow_plugins(&self.services.plugins);
        self.leave_lost_screens(ctx);

        // An update stops the plugin, and on these pages the user may be waiting for one. A film needs the device.
        let screen = self.nav.current();
        if self.settings_screen.is_open() || screen.asks_plugins() || screen.is_player() {
            return;
        }

        self.services.plugins.keep_up_to_date(now);
    }
}

/// Platform, theme, fonts and the async runtime, before anything else needs them.
fn prepare(ctx: &egui::Context, host: Host) -> Theme {
    let theme = Theme::dark().for_profile(host.profile);
    let fonts = host.fonts.clone();

    platform::install(ctx, host);
    theme.apply(ctx);

    crate::theme::fonts::install(ctx, &fonts);
    ctx.plugin_or_default::<egui_async::EguiAsyncPlugin>();

    theme
}

impl eframe::App for App {
    /// Clear wherever nothing is painted, so a video layer below the window shows there.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        chrome::release_after_os_grab(ctx, raw_input);
        let events = platform::take_input(ctx, raw_input);
        self.device_events.extend(events);
        focus::begin_frame(ctx, raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        platform::begin_frame(ctx);
        platform::set_overscan(ctx, self.services.settings.general.overscan);
        if !platform::profile(ctx).is_desktop_window() {
            self.pause_in_background(ctx);
        }

        self.handle_device_events(ctx);
        let net = jobs::net_config(&self.services.settings);
        self.services.images.poll(ctx, &net, &self.services.settings.tmdb.proxy_url);
        self.services.tmdb_cards.poll(ctx);

        // The answer comes second, because the refusal may be from the proxy used before.
        self.services.drop_refused_keyless();
        self.services.poll_tmdb_proxy();
        self.sync_tmdb();
        self.sync_torrserver(ctx);
        self.look_after_plugins(ctx);

        if self.services.take_home_refresh() {
            self.home.refresh();
        }

        if self.nav.current().is_player() {
            self.player.tick(&mut self.services, ctx);
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.ctx().plugin_or_default::<egui_async::EguiAsyncPlugin>();

        let theme = self.theme.clone();
        let escape = self.back_on_escape(ui);
        let window = self.show_window(ui, &theme);
        let action = window.chrome.or(escape).or(window.screen);

        let ctx = ui.ctx().clone();
        self.onboarding.ui(&ctx, &mut self.services, &theme);

        self.services.toasts.show(&ctx, &theme);
        focus::end_frame(&ctx, &theme);
        platform::end_frame(&ctx);

        self.take_pending_play(&ctx);
        if let Some(action) = action {
            self.apply_nav(action, ui.input(|i| i.time), &ctx);
        }

        self.services.images.end_frame();
        self.services.load_tmdb_cards(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.services.close();
    }
}
