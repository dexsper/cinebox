//! First-run wizard: language, fitting a TV's screen, TMDB key, parser,
//! TorrServer. Every step can be skipped; the settings drawer can start the
//! wizard again.

mod card;
mod steps;

use std::borrow::Cow;
use std::convert::Infallible;

use cinebox_tmdb::ProxyInfo;
use egui::{Align, Context, Layout, RichText, Ui, vec2};
use egui_async::Bind;
use egui_material_icons::icons::{ICON_ARROW_BACK, ICON_ARROW_FORWARD, ICON_CLOSE};
use rust_i18n::t;

use crate::platform;
use crate::services::Services;
use crate::services::discovery::{Discovery, DiscoveryCtx, discover_services};
use crate::services::jobs::{self, JobError};
use crate::theme::Theme;
use crate::widgets::button::{self, Opts};
use crate::widgets::{focus, intro};

const FOOTER_BUTTON: egui::Vec2 = vec2(132.0, 36.0);
/// Buttons a finger hits on a phone.
const TOUCH_H: f32 = 44.0;
/// Header, title, and footer around the scrolling step body.
const CARD_CHROME_H: f32 = 220.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Language,
    Screen,
    Tmdb,
    Parser,
    TorrServer,
    Done,
}

/// The steps this device walks through. Where the screen may crop the
/// picture, it is fitted right after the language, before anything else is
/// laid out against its edges.
#[derive(Clone, Copy)]
struct Route(&'static [Step]);

impl Route {
    const CROPPING_SCREEN: [Step; 6] =
        [Step::Language, Step::Screen, Step::Tmdb, Step::Parser, Step::TorrServer, Step::Done];

    const WHOLE_SCREEN: [Step; 5] = [Step::Language, Step::Tmdb, Step::Parser, Step::TorrServer, Step::Done];

    fn of(ctx: &Context) -> Self {
        if platform::profile(ctx).overscan {
            return Self(&Self::CROPPING_SCREEN);
        }

        Self(&Self::WHOLE_SCREEN)
    }

    fn len(self) -> usize {
        self.0.len()
    }

    fn index(self, step: Step) -> usize {
        self.0.iter().position(|item| *item == step).unwrap_or(0)
    }

    fn next(self, step: Step) -> Step {
        let next = self.0.get(self.index(step) + 1);
        next.copied().unwrap_or(step)
    }

    fn prev(self, step: Step) -> Step {
        let Some(index) = self.index(step).checked_sub(1) else {
            return step;
        };

        self.0[index]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WizardNav {
    Back,
    Next,
    Finish,
}

/// One connection check per service, started when its address or key commits.
struct Probes {
    tmdb: Bind<String, JobError>,
    proxy: Bind<Option<ProxyInfo>, Infallible>,
    parser: Bind<String, JobError>,
    torr: Bind<String, JobError>,
}

impl Default for Probes {
    fn default() -> Self {
        Self { tmdb: Bind::new(true), proxy: Bind::new(true), parser: Bind::new(true), torr: Bind::new(true) }
    }
}

pub(crate) struct OnboardingScreen {
    open: bool,
    opened_at: Option<f64>,
    step: Step,
    discovery: Bind<Discovery, JobError>,
    probes: Probes,
    show_torr_auth: bool,
    /// The step changed since the last frame.
    arrived: bool,
}

impl Default for OnboardingScreen {
    fn default() -> Self {
        Self {
            open: false,
            opened_at: None,
            step: Step::Language,
            discovery: Bind::new(true),
            probes: Probes::default(),
            show_torr_auth: false,
            arrived: false,
        }
    }
}

impl OnboardingScreen {
    #[must_use]
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    /// Start from the first step and look for local services in the background.
    pub(crate) fn open(&mut self, svc: &Services, now: f64) {
        *self = Self::default();
        self.open = true;
        self.opened_at = Some(now);
        self.show_torr_auth = !svc.settings.torrserver.username.is_empty();

        self.search_services(svc);
        self.check_configured(svc);
    }

    fn search_services(&mut self, svc: &Services) {
        let job = discover_services(discovery_ctx(svc));
        self.discovery.clear();
        self.discovery.request(job);
    }

    /// Open without touching the network, fully faded in.
    #[cfg(test)]
    pub(crate) fn open_offline(&mut self) {
        *self = Self::default();
        self.open = true;
    }

    pub(crate) fn ui(&mut self, ctx: &Context, svc: &mut Services, theme: &Theme) {
        if !self.open {
            return;
        }

        let now = ctx.input(|i| i.time);
        let t = intro::t(self.opened_at, now);
        if intro::running(self.opened_at, now) {
            ctx.request_repaint();
        }

        let max_body_h = card::max_body_height(ctx, theme, CARD_CHROME_H);
        let mut nav = None;
        card::show(ctx, theme, t, |ui| {
            nav = self.card_contents(ui, svc, theme, max_body_h);
        });

        if self.step == Step::Screen {
            crate::widgets::overscan::corner_marks(ctx, theme);
        }

        if let Some(nav) = nav {
            self.apply(nav, svc, Route::of(ctx));
        }
    }

    fn card_contents(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme, max_body_h: f32) -> Option<WizardNav> {
        let later = self.header(ui, theme);
        ui.add_space(16.0);
        self.title(ui, svc, theme);
        ui.add_space(20.0);

        if card::scrolls_whole(ui.ctx()) {
            self.step_body(ui, svc, theme);
        } else {
            egui::ScrollArea::vertical()
                .max_height(max_body_h)
                .auto_shrink([false, true])
                .show(ui, |ui| self.step_body(ui, svc, theme));
        }

        ui.add_space(24.0);
        let footer = self.footer(ui, svc, theme);
        later.or(footer)
    }

    fn step_body(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) {
        let arrived = std::mem::take(&mut self.arrived);
        match self.step {
            Step::Language => steps::language(ui, svc, theme),
            Step::Screen => steps::screen(ui, svc, theme, arrived),
            Step::Tmdb => self.tmdb_step(ui, svc, theme),
            Step::Parser => self.parser_step(ui, svc, theme),
            Step::TorrServer => self.torr_step(ui, svc, theme),
            Step::Done => self.done_step(ui, svc, theme),
        }
    }

    /// Step counter on the left, "Set up later" on the right.
    fn header(&self, ui: &mut Ui, theme: &Theme) -> Option<WizardNav> {
        let route = Route::of(ui.ctx());
        let number = (route.index(self.step) + 1).to_string();
        let total = route.len().to_string();
        let counter = t!("wizard.step_of", number = number, total = total);

        let mut later = false;
        let label = t!("wizard.later");
        let is_compact = platform::compact(ui.ctx()).is_some();
        let opts = Opts::secondary(vec2(0.0, if is_compact { TOUCH_H } else { 28.0 }));
        let counter = RichText::new(counter).size(theme.text_small).color(theme.muted);
        if is_compact && !header_fits(ui, theme, &counter, &label, opts) {
            // A long counter and button take a line each, the button at the right.
            ui.label(counter);
            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                later = button::icon_label(ui, theme, ICON_CLOSE, &label, opts);
            });

            return later.then_some(WizardNav::Finish);
        }

        ui.horizontal(|ui| {
            ui.label(counter);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                later = button::icon_label(ui, theme, ICON_CLOSE, &label, opts);
            });
        });

        later.then_some(WizardNav::Finish)
    }

    fn title(&self, ui: &mut Ui, svc: &Services, theme: &Theme) {
        let (title, subtitle) = step_copy(self.step, svc);
        let title_font = theme.title_font(theme.text_display);
        ui.label(RichText::new(title).font(title_font).color(theme.title));
        ui.add_space(6.0);
        ui.label(RichText::new(subtitle).size(theme.text_body).color(theme.muted_bright));
    }

    fn footer(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme) -> Option<WizardNav> {
        let mut nav = None;
        let is_compact = platform::compact(ui.ctx()).is_some();
        let size = if is_compact { vec2(FOOTER_BUTTON.x, TOUCH_H) } else { FOOTER_BUTTON };
        let back_label = (self.step != Step::Language).then(|| t!("wizard.back"));
        let label = self.next_label(svc);
        let buttons = FooterButtons { back: back_label.as_deref(), next: &label, size };
        if is_compact && !footer_fits(ui, theme, &buttons) {
            return self.stacked_footer(ui, theme, &buttons);
        }

        ui.horizontal(|ui| {
            if let Some(back) = buttons.back {
                let opts = Opts::secondary(size);
                if button::icon_label(ui, theme, ICON_ARROW_BACK, back, opts) {
                    nav = Some(WizardNav::Back);
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let opts = Opts::primary(size);
                let next = button::icon_label_response(ui, theme, ICON_ARROW_FORWARD, &label, opts);
                // Unless the step marked its current choice, OK keeps moving forward.
                focus::prefer(&next);
                if next.clicked() {
                    nav = Some(self.forward());
                }
            });
        });

        nav
    }

    /// On a phone too narrow for both buttons side by side: each takes the
    /// full width, Next above Back. Back is still made first, so the focus
    /// order stays the same.
    fn stacked_footer(&self, ui: &mut Ui, theme: &Theme, buttons: &FooterButtons<'_>) -> Option<WizardNav> {
        let width = ui.available_width();
        let row_h = buttons.size.y;
        let gap = ui.spacing().item_spacing.y;
        let rows = if buttons.back.is_some() { 2.0 } else { 1.0 };
        let (rect, _) = ui.allocate_exact_size(vec2(width, rows * row_h + (rows - 1.0) * gap), egui::Sense::hover());
        let next_rect = egui::Rect::from_min_size(rect.min, vec2(width, row_h));
        let full = vec2(width, row_h);
        let mut nav = None;

        if let Some(back) = buttons.back {
            let back_rect = next_rect.translate(vec2(0.0, row_h + gap));
            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(back_rect));
            if button::icon_label(&mut row, theme, ICON_ARROW_BACK, back, Opts::secondary(full)) {
                nav = Some(WizardNav::Back);
            }
        }

        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(next_rect));
        let next = button::icon_label_response(&mut row, theme, ICON_ARROW_FORWARD, buttons.next, Opts::primary(full));
        focus::prefer(&next);
        if next.clicked() {
            nav = Some(self.forward());
        }

        nav
    }

    fn forward(&self) -> WizardNav {
        if self.step == Step::Done {
            return WizardNav::Finish;
        }

        WizardNav::Next
    }

    /// "Skip" while the step's service is not set, so moving on never looks
    /// like it saved something.
    fn next_label(&self, svc: &Services) -> Cow<'static, str> {
        if self.step == Step::Done {
            return t!("wizard.start");
        }

        if steps::is_set(self.step, &svc.settings) {
            return t!("wizard.next");
        }

        t!("wizard.skip")
    }

    fn apply(&mut self, nav: WizardNav, svc: &mut Services, route: Route) {
        match nav {
            WizardNav::Back => self.go_to(route.prev(self.step)),
            WizardNav::Next => self.go_to(route.next(self.step)),
            WizardNav::Finish => self.finish(svc),
        }
    }

    fn go_to(&mut self, step: Step) {
        self.arrived = step != self.step;
        self.step = step;
    }

    /// Closing at any step counts: the wizard does not come back on its own.
    fn finish(&mut self, svc: &mut Services) {
        self.open = false;
        svc.settings.general.onboarded = true;
        svc.persist();
    }
}

/// The footer's captions and the size of its buttons.
struct FooterButtons<'a> {
    /// None on the first step.
    back: Option<&'a str>,
    next: &'a str,
    size: egui::Vec2,
}

/// Back and Next fit side by side.
fn footer_fits(ui: &Ui, theme: &Theme, buttons: &FooterButtons<'_>) -> bool {
    let next = button::icon_label_width(ui, theme, ICON_ARROW_FORWARD, buttons.next, Opts::primary(buttons.size));
    let Some(back) = buttons.back else { return next <= ui.available_width() };

    let back = button::icon_label_width(ui, theme, ICON_ARROW_BACK, back, Opts::secondary(buttons.size));

    back + ui.spacing().item_spacing.x + next <= ui.available_width()
}

/// The step counter and "Set up later" fit on one line.
fn header_fits(ui: &Ui, theme: &Theme, counter: &RichText, later: &str, opts: Opts) -> bool {
    let counter_font = theme.ui_font(theme.text_small);
    let counter_w = ui.painter().layout_no_wrap(counter.text().to_owned(), counter_font, theme.muted).size().x;
    let later_w = button::icon_label_width(ui, theme, ICON_CLOSE, later, opts);

    counter_w + ui.spacing().item_spacing.x + later_w <= ui.available_width()
}

fn step_copy(step: Step, svc: &Services) -> (Cow<'static, str>, Cow<'static, str>) {
    match step {
        Step::Language => (t!("wizard.language_title"), t!("wizard.language_body")),
        Step::Screen => (t!("wizard.screen_title"), t!("wizard.screen_body")),
        Step::Tmdb => (t!("wizard.tmdb_title"), tmdb_body(svc)),
        Step::Parser => (t!("wizard.parser_title"), t!("wizard.parser_body")),
        Step::TorrServer => (t!("wizard.torr_title"), t!("wizard.torr_body")),
        Step::Done => (t!("wizard.done_title"), t!("wizard.done_body")),
    }
}

fn tmdb_body(svc: &Services) -> Cow<'static, str> {
    if svc.settings.tmdb.keyless {
        return t!("wizard.tmdb_body_keyless");
    }

    t!("wizard.tmdb_body")
}

fn discovery_ctx(svc: &Services) -> DiscoveryCtx {
    let settings_file = svc.store.as_ref().map(cinebox_core::SettingsStore::path);
    let config_dir = settings_file.and_then(std::path::Path::parent);

    DiscoveryCtx {
        net: jobs::net_config(&svc.settings),
        db: svc.db.clone(),
        config_dir: config_dir.map(std::path::Path::to_path_buf),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_walk_forward_and_back_within_bounds() {
        let route = Route(&Route::WHOLE_SCREEN);
        assert_eq!(route.prev(Step::Language), Step::Language);
        assert_eq!(route.next(Step::Language), Step::Tmdb);
        assert_eq!(route.next(Step::TorrServer), Step::Done);
        assert_eq!(route.next(Step::Done), Step::Done);
        assert_eq!(route.prev(Step::Done), Step::TorrServer);
    }

    #[test]
    fn a_cropping_screen_is_fitted_right_after_the_language() {
        let route = Route(&Route::CROPPING_SCREEN);
        assert_eq!(route.next(Step::Language), Step::Screen);
        assert_eq!(route.next(Step::Screen), Step::Tmdb);
        assert_eq!(route.prev(Step::Tmdb), Step::Screen);
    }
}
