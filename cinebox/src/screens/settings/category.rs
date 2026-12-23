//! What the drawer asks of every category.

use egui::{Id, Ui};
use egui_material_icons::MaterialIcon;

use super::catalog::CategoryId;
use super::controls::{nav_header, paint_errors};
use crate::app::nav::NavAction;
use crate::i18n::tr;
use crate::services::Services;
use crate::theme::Theme;
use crate::widgets::scroll;

/// The row of a category in the list. Texts are i18n keys.
#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub id: CategoryId,

    /// The focus and the scroll position are kept under it.
    pub key: &'static str,

    pub title: &'static str,

    pub subtitle: &'static str,

    pub icon: MaterialIcon,
}

/// A category of settings: a page, and any pages opened over it.
pub(super) trait Category {
    fn entry(&self) -> Entry;

    /// Paints the page on top. Its arrow asks for [`NavAction::GoBack`], which comes back as [`Self::on_back`].
    fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) -> Option<NavAction>;

    /// Closes the page on top. `false` when that is the first one: the user leaves the category, and what mattered
    /// only on this visit is forgotten. To leave at once, the drawer calls this until `false`.
    fn on_back(&mut self) -> bool;
}

/// A category of one page.
pub(super) trait OnePage {
    const ENTRY: Entry;

    /// What is under the header, inside the page's scroll area.
    fn body(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme);
}

impl<P: OnePage> Category for P {
    fn entry(&self) -> Entry {
        P::ENTRY
    }

    fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) -> Option<NavAction> {
        let Entry { key, title, .. } = P::ENTRY;

        page(ui, theme, Id::new(key), &tr(title), |ui| {
            ui.add_space(4.0);
            paint_errors(ui, svc, theme);
            ui.add_space(8.0);

            scroll::vertical(ui, ("settings-fields", key), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                self.body(ui, svc, theme);
            });

            None
        })
    }

    fn on_back(&mut self) -> bool {
        false
    }
}

/// A page under its header, whose arrow asks for [`NavAction::GoBack`].
///
/// `id` is the page's own: what is typed into a field is kept under the ids of the field and the page, and fields of
/// different pages may have the same caption.
pub(super) fn page(
    ui: &mut Ui,
    theme: &Theme,
    id: Id,
    title: &str,
    body: impl FnOnce(&mut Ui) -> Option<NavAction>,
) -> Option<NavAction> {
    let paint = |page: &mut Ui| {
        let is_left = nav_header(page, theme, title);

        // Painted even when the user leaves: a field gives back what was typed only when it is painted without focus.
        let action = body(page);

        if is_left { Some(NavAction::GoBack) } else { action }
    };

    ui.push_id(id, paint).inner
}
