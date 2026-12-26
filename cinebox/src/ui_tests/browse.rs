use cinebox_core::{LibraryMark, ListStatus, Section};
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use egui_material_icons::icons::ICON_LOCAL_MOVIES;
use rust_i18n::t;

use crate::app::nav::{NavAction, RailEntry};
use crate::theme::Theme;
use crate::widgets::button::{self, ExpandingIcon};
use crate::widgets::focus::Reach;
use crate::widgets::lists::{self, MenuPick};
use crate::widgets::rail::{self, BackButton, Rail, SettingsButton};

struct State<T> {
    theme: Theme,
    fonts: bool,
    out: Option<T>,
}

impl<T> State<T> {
    fn new() -> Self {
        Self { theme: Theme::dark(), fonts: false, out: None }
    }
}

/// First frame installs fonts and icons; later frames run `paint`.
fn harness<T: 'static>(
    mut paint: impl FnMut(&mut egui::Ui, &Theme) -> Option<T> + 'static,
) -> Harness<'static, State<T>> {
    Harness::builder().with_size(vec2(640.0, 480.0)).build_ui_state(
        move |ui, state: &mut State<T>| {
            if !state.fonts {
                crate::theme::fonts::install(ui.ctx(), &crate::platform::FontFiles::embedded());
                state.theme.apply(ui.ctx());
                state.fonts = true;
                return;
            }

            if let Some(out) = paint(ui, &state.theme) {
                state.out = Some(out);
            }
        },
        State::new(),
    )
}

/// The side menu on Home of a desktop.
fn rail_harness(back: BackButton) -> Harness<'static, State<NavAction>> {
    let home = Rail {
        active: Some(RailEntry::Home),
        origin: RailEntry::Home,
        reach: Reach::Cone,
        back,
        settings: SettingsButton::Closed,
    };

    let mut harness = harness(move |ui, theme| rail::show(ui, ui.max_rect(), theme, home));
    harness.run();

    harness
}

fn click_on_rail(back: BackButton, label: &str) -> Option<NavAction> {
    let mut harness = rail_harness(back);
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.run();

    harness.state().out.clone()
}

#[test]
fn collapsed_rail_item_is_clickable_by_its_label() {
    let anime = NavAction::OpenRail(RailEntry::Section(Section::Anime));

    assert_eq!(click_on_rail(BackButton::Idle, &t!("rail.anime")), Some(anime));
}

#[test]
fn the_rail_has_settings_and_back() {
    assert_eq!(click_on_rail(BackButton::Ready, &t!("nav.settings")), Some(NavAction::OpenSettings));
    assert_eq!(click_on_rail(BackButton::Ready, &t!("nav.back")), Some(NavAction::GoBack));
}

#[test]
fn back_without_a_way_back_keeps_its_place_and_does_nothing() {
    let home = t!("rail.home");
    let top_of_home = |back| rail_harness(back).get_by_role_and_label(Role::Button, &home).rect().top();

    assert_eq!(click_on_rail(BackButton::Idle, &t!("nav.back")), None);
    assert!((top_of_home(BackButton::Idle) - top_of_home(BackButton::Ready)).abs() < f32::EPSILON);
    assert!(top_of_home(BackButton::Absent) < top_of_home(BackButton::Idle));
}

#[test]
fn collapsed_icon_button_is_clickable_by_its_label() {
    let mut harness = harness(|ui, theme| {
        let label = t!("media.trailers");
        let spec = ExpandingIcon {
            id_salt: "test-trailers",
            icon: ICON_LOCAL_MOVIES,
            label: label.as_ref(),
            height: 46.0,
            tint: theme.title,
            selected: false,
        };
        button::expanding_icon(ui, theme, &spec).clicked().then_some(())
    });
    harness.run();

    harness.get_by_role_and_label(Role::Button, t!("media.trailers").as_ref()).click();
    harness.run();

    assert_eq!(harness.state().out, Some(()));
}

mod lists_menu {
    use super::*;

    fn menu_harness(mark: LibraryMark) -> Harness<'static, State<MenuPick>> {
        harness(move |ui, theme| lists::menu(ui, theme, mark))
    }

    #[test]
    fn picking_a_status_replaces_the_current_one() {
        let mut harness = menu_harness(LibraryMark { status: Some(ListStatus::Planned), liked: false });
        harness.run();

        harness.get_by_role_and_label(Role::CheckBox, t!("library.completed").as_ref()).click();
        harness.run();

        assert_eq!(harness.state().out, Some(MenuPick::Status(Some(ListStatus::Completed))));
    }

    #[test]
    fn picking_the_active_status_clears_it() {
        let mut harness = menu_harness(LibraryMark { status: Some(ListStatus::Watching), liked: true });
        harness.run();

        harness.get_by_role_and_label(Role::CheckBox, t!("library.watching").as_ref()).click();
        harness.run();

        assert_eq!(harness.state().out, Some(MenuPick::Status(None)));
    }
}
