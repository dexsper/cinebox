//! The phone's Sections menu with the sections of plugins.

use cinebox_core::Section;
use cinebox_plugins::{PluginId, SectionId};
use egui::{Rect, pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use rust_i18n::t;

use super::support::{self, Device, PHONE, PHONE_ON_ITS_SIDE};
use crate::app::nav::RailEntry;
use crate::app::pages::Pages;
use crate::services::plugins::SectionEntry;
use crate::widgets::{compact_nav, menu};

const BAR_H: f32 = 52.0;

struct Phone {
    active: Option<RailEntry>,
}

fn section(plugin: &str, title: &str) -> SectionEntry {
    let id = PluginId::parse(&format!("com.example.{}", plugin.to_lowercase())).unwrap();

    SectionEntry {
        id: SectionId { plugin: id, section: title.to_owned() },
        title: title.to_owned(),
        icon: None,
        plugin_name: plugin.to_owned(),
    }
}

/// The phone's navigation, which goes where it is told to.
fn phone(device: Device, sections: &[SectionEntry]) -> Harness<'static, Phone> {
    let state = Phone { active: Some(RailEntry::Home) };

    let mut harness = support::page(device, state, |ui, theme, state| {
        let screen = ui.ctx().content_rect();
        let picked = if screen.width() < screen.height() {
            compact_nav::bottom_bar(ui, theme, state.active)
        } else {
            let body = Rect::from_min_max(pos2(screen.left(), BAR_H), screen.max);
            compact_nav::slim_rail(ui, body, theme, state.active)
        };
        state.active = picked.or(state.active);
    });

    menu::list_plugins(&harness.ctx, sections, &mut Pages::default());
    harness.run();
    harness
}

/// Scrolls the menu to the row first, as a finger would.
fn tap(harness: &mut Harness<'_, Phone>, label: &str) {
    harness.query_all_by_label(label).last().unwrap().scroll_to_me();
    harness.run();
    harness.query_all_by_label(label).last().unwrap().click();
    harness.run();
}

/// Where the texts are painted on the line of the row with this label.
fn texts_beside(harness: &Harness<'_, Phone>, label: &str) -> Vec<Rect> {
    let row = harness.get_by_label(label).rect();
    let shapes = harness.output().shapes.iter().map(|clipped| &clipped.shape);
    let texts = shapes.filter_map(|shape| if let egui::Shape::Text(text) = shape { Some(text) } else { None });
    let places = texts.map(egui::epaint::TextShape::visual_bounding_rect);

    places.filter(|place| row.y_range().contains(place.center().y)).collect()
}

fn is_shown(harness: &Harness<'_, Phone>, label: &str) -> bool {
    harness.query_by_label(label).is_some()
}

#[test]
fn a_section_of_a_plugin_is_picked_from_the_sections_menu() {
    for device in [PHONE, PHONE_ON_ITS_SIDE] {
        let Device { name, .. } = device;
        let mut harness = phone(device, &[section("Tele", "Channels")]);
        tap(&mut harness, &t!("rail.sections"));

        tap(&mut harness, "Channels");

        assert!(matches!(harness.state().active, Some(RailEntry::Plugin(_))), "{name}");
        assert!(!is_shown(&harness, &t!("rail.anime")), "the menu closes, {name}");
        // The button stands for the section now.
        assert!(is_shown(&harness, "Channels"), "{name}");
    }
}

#[test]
fn a_group_opens_inside_the_menu() {
    for device in [PHONE, PHONE_ON_ITS_SIDE] {
        let Device { name, .. } = device;
        let mut harness = phone(device, &[section("Cinema", "Films"), section("Cinema", "Shows")]);
        tap(&mut harness, &t!("rail.sections"));
        assert!(!is_shown(&harness, "Films"), "{name}");

        tap(&mut harness, "Cinema");
        tap(&mut harness, "Shows");

        assert!(matches!(harness.state().active, Some(RailEntry::Plugin(_))), "{name}");
    }
}

#[test]
fn a_group_that_opens_at_the_end_of_the_menu_scrolls_into_view() {
    let groups = (1..=12).map(|group| format!("Group{group}"));
    let sections = groups.flat_map(|group| (1..=3).map(move |number| section(&group, &format!("{group}, {number}"))));
    let sections: Vec<_> = sections.collect();

    for device in [PHONE, PHONE_ON_ITS_SIDE] {
        let mut harness = phone(device, &sections);
        tap(&mut harness, &t!("rail.sections"));

        tap(&mut harness, "Group12");

        let button = harness.get_by_label(&t!("rail.sections")).rect();
        let end = if device.size == PHONE.size { button.top() } else { device.size.y };
        let header = harness.get_by_label("Group12").rect();
        let last = harness.get_by_label("Group12, 3").rect();
        assert!(header.top() > 0.0, "{header} on {}", device.name);
        assert!(last.bottom() < end, "{last} on {}", device.name);
    }
}

#[test]
fn the_menu_never_covers_its_button_while_a_group_opens() {
    let mut harness = phone(PHONE, &[section("Cinema", "Films"), section("Cinema", "Shows")]);
    tap(&mut harness, &t!("rail.sections"));
    let button = harness.get_by_label(&t!("rail.sections")).rect();

    harness.get_by_label("Cinema").click();
    let mut bottoms = Vec::new();

    for _ in 0..5 {
        harness.step();
        bottoms.extend(harness.query_by_label("Shows").map(|row| row.rect().bottom()));
    }

    let lowest = bottoms.into_iter().reduce(f32::max).expect("the group opens");
    assert!(lowest < button.top(), "{lowest} against {button}");
}

#[test]
fn an_open_menu_is_laid_out_once_a_frame() {
    let mut harness = phone(PHONE, &[section("Cinema", "Films"), section("Cinema", "Shows")]);
    tap(&mut harness, &t!("rail.sections"));
    let passes = harness.ctx.cumulative_pass_nr();

    harness.run_steps(10);

    assert_eq!(harness.ctx.cumulative_pass_nr() - passes, 10);
}

#[test]
fn a_menu_taller_than_the_screen_scrolls() {
    let sections = (1..=30).map(|number| section(&format!("P{number}"), &format!("Section {number}")));
    let mut harness = phone(PHONE, &sections.collect::<Vec<_>>());
    tap(&mut harness, &t!("rail.sections"));
    let first = harness.get_by_label(&t!("rail.movies")).rect();

    tap(&mut harness, "Section 30");

    assert!(first.top() > 0.0, "the menu starts on the screen");
    assert!(matches!(harness.state().active, Some(RailEntry::Plugin(_))));
}

#[test]
fn a_long_title_ends_inside_its_row() {
    // A manifest may have both a word without an end and a line break.
    let title = format!("{}\nХ", "Х".repeat(100));
    let mut harness = phone(PHONE, &[section("Tele", &title)]);
    tap(&mut harness, &t!("rail.sections"));

    let texts = texts_beside(&harness, &title);

    assert_ne!(texts, []);
    let row = harness.get_by_label(&title).rect();
    assert!(texts.iter().all(|text| row.contains_rect(*text)), "{texts:?} in {row}");
}

#[test]
fn without_plugins_the_menu_has_the_apps_own_sections() {
    let mut harness = phone(PHONE, &[]);
    tap(&mut harness, &t!("rail.sections"));
    let labels = Section::ALL.map(|section| crate::i18n::section_title(section).into_owned());

    let rows = labels.each_ref().map(|label| harness.get_by_label(label).rect());

    let bar = harness.get_by_label(&t!("rail.sections")).rect();
    assert!(rows.is_sorted_by(|upper, lower| upper.bottom() < lower.top()));
    assert!(rows[3].bottom() < bar.top(), "nothing is below the last one");
}
