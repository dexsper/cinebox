//! Settings as a right-hand overlay drawer. Its categories are listed in [`catalog`].

mod catalog;
mod category;
mod controls;
mod fields;
mod general;
mod parser;
mod player;
mod plugins;
mod speed;
mod tmdb;
mod torrserver;

use egui::Ui;
use rust_i18n::t;

use crate::app::nav::{NavAction, SettingsPage};
use crate::services::Services;
use crate::theme::Theme;
use crate::widgets::drawer::Overlay;
use crate::widgets::heading;
use crate::widgets::{focus, scroll};
use catalog::{Categories, CategoryId};
use category::Category;
use controls::{category_row, paint_errors, wizard_row};

#[derive(Default)]
pub(crate) struct SettingsScreen {
    overlay: Overlay,

    category: Option<CategoryId>,

    /// The category just left for the list, whose row takes the D-pad back.
    left_category: Option<CategoryId>,

    categories: Categories,
}

impl SettingsScreen {
    pub(crate) fn is_open(&self) -> bool {
        self.overlay.is_open()
    }

    pub(crate) fn toggle(&mut self, now: f64) {
        self.overlay.toggle(now);
    }

    pub(crate) fn close(&mut self, now: f64) {
        if self.overlay.is_open() {
            self.overlay.begin_close(now);
        }
    }

    /// Open the drawer (if closed) straight on `page`.
    pub(crate) fn open_at(&mut self, page: SettingsPage, now: f64) {
        if !self.overlay.is_open() {
            self.overlay.begin_open(now);
        }

        self.leave_category();
        self.category = Some(CategoryId::from(page));
    }

    /// Consume Escape / chrome Back. `true` if the drawer handled it.
    pub(crate) fn on_back(&mut self, now: f64) -> bool {
        if !self.overlay.is_blocking(now) {
            return false;
        }

        if !self.overlay.is_open() {
            return true;
        }

        if !self.close_page() {
            self.overlay.begin_close(now);
        }

        true
    }

    /// Returns navigation the drawer asks for. The arrow over a page asks for [`NavAction::GoBack`] and relies on
    /// the app to call [`Self::on_back`], as it does for Escape.
    #[must_use]
    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) -> Option<NavAction> {
        let now = ui.input(|i| i.time);

        if !self.overlay.is_blocking(now) {
            self.leave_category();
            self.left_category = None;
        }

        let mut action = None;
        let mut overlay = std::mem::take(&mut self.overlay);
        overlay.paint(ui, theme, "cinebox-settings", |ui, theme| action = self.paint_body(ui, svc, theme));
        self.overlay = overlay;

        action
    }

    /// Closes the page on top. `false` on the list of categories, which has nothing under it.
    fn close_page(&mut self) -> bool {
        let Some(category) = self.current_category() else { return false };

        if !category.on_back() {
            self.left_category = self.category.take();
        }

        true
    }

    /// Goes back to the list, however many pages are open over it.
    fn leave_category(&mut self) {
        while self.close_page() {}
    }

    fn current_category(&mut self) -> Option<&mut dyn Category> {
        self.categories.get(self.category?)
    }

    fn paint_body(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) -> Option<NavAction> {
        let Some(category) = self.current_category() else { return self.paint_list(ui, svc, theme) };

        category.ui(ui, svc, theme)
    }

    fn paint_list(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme) -> Option<NavAction> {
        let mut action = None;

        heading::drawer(ui, theme, t!("settings.title").as_ref());
        ui.add_space(4.0);
        paint_errors(ui, svc, theme);
        ui.add_space(12.0);

        scroll::vertical(ui, "settings-categories", |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;

            if wizard_row(ui, theme) {
                action = Some(NavAction::OpenOnboarding);
            }

            for category in self.categories.all() {
                let entry = category.entry();
                let row = category_row(ui, theme, &entry);
                if self.left_category == Some(entry.id) {
                    focus::prefer(&row);
                }

                if row.clicked() {
                    self.category = Some(entry.id);
                }
            }
        });

        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_closed() {
        let screen = SettingsScreen::default();

        assert!(!screen.is_open());
    }

    #[test]
    fn toggle_opens_and_closes() {
        let mut screen = SettingsScreen::default();

        screen.toggle(1.0);
        assert!(screen.is_open());
        assert!(screen.on_back(1.1));
        assert!(!screen.is_open());
    }

    #[test]
    fn opens_straight_on_the_plugins() {
        let mut screen = SettingsScreen::default();

        screen.open_at(SettingsPage::Plugins, 0.0);

        assert!(screen.is_open());
        assert_eq!(screen.category, Some(CategoryId::Plugins));
    }

    #[test]
    fn back_leaves_category_then_closes() {
        let mut screen = SettingsScreen::default();

        screen.toggle(0.0);
        screen.category = Some(CategoryId::Player);

        assert!(screen.on_back(0.1));
        assert!(screen.is_open());
        assert_eq!(screen.category, None);
        assert_eq!(screen.left_category, Some(CategoryId::Player));

        assert!(screen.on_back(0.2));
        assert!(!screen.is_open());

        assert!(screen.on_back(0.3));
        assert!(!screen.is_open());
    }

    #[test]
    fn back_ignored_when_closed() {
        let mut screen = SettingsScreen::default();

        assert!(!screen.on_back(0.0));
    }
}
