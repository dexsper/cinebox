//! Tiles as shelves and grids lay them out on every kind of screen.

use std::sync::Arc;

use cinebox_core::{Store, TmdbId};
use cinebox_plugins::Poster;
use egui::accesskit::Role;
use egui::{Rect, Shape, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable as _;

use super::*;
use crate::screens::paged::{self, GridStyle};
use crate::screens::shelf;
use crate::services::db_block_on;
use crate::title::{PosterRef, TitleId, plugin_card};
use crate::ui_tests::support::{self, DESKTOP, DEVICES, Device, PHONE, offline_services};
use crate::widgets::poster::Fit;

const SMALL_WINDOW: Device = Device { size: vec2(600.0, 400.0), ..DESKTOP };

const SHAPES: [CardShape; 3] = [CardShape::Poster, CardShape::Wide, CardShape::Square];

/// Rounding of the layout.
const SLACK: f32 = 0.1;

struct Page<T> {
    items: Vec<T>,
    services: Services,
    pressed: Option<TitleId>,
}

type Show<T> = for<'a> fn(&mut Ui, &Services, &Theme, &'a [T]) -> Option<&'a T>;

fn page<T: Tiled + 'static>(device: Device, items: Vec<T>, show: Show<T>) -> Harness<'static, Page<T>> {
    let state = Page { items, services: offline_services(), pressed: None };

    support::page(device, state, move |ui, theme, page| {
        if let Some(item) = show(ui, &page.services, theme, &page.items) {
            page.pressed = Some(TitleId::from(item.id()));
        }
    })
}

fn show_grid<'a, T: Tiled>(ui: &mut Ui, svc: &Services, theme: &Theme, items: &'a [T]) -> Option<&'a T> {
    let style = GridStyle { shape: shape_of(items), ..GridStyle::default() };

    paged::tile_grid(ui, svc, theme, items, style)
}

fn show_shelf<'a, T: Tiled>(ui: &mut Ui, svc: &Services, theme: &Theme, items: &'a [T]) -> Option<&'a T> {
    shelf::section_shelf(ui, &shelf::CardRow { title: "Shelf", salt: "shelf", items }, None, svc, theme).pressed
}

fn cards(count: usize, shape: CardShape) -> Vec<PluginCard> {
    (0..count).map(|index| PluginCard { shape, ..plugin_card(&index.to_string()) }).collect()
}

fn film(year: Option<u16>) -> CatalogItem {
    let title = String::from("Dune");

    CatalogItem { id: TmdbId::new(1), kind: MediaKind::Movie, title, year, vote: Some(7.9), poster_path: None }
}

/// The tiles, in the order of their items.
fn tiles<T>(harness: &Harness<'_, Page<T>>) -> Vec<Rect> {
    harness.query_all_by_role(Role::Button).map(|tile| tile.rect()).collect()
}

fn painted_texts<T>(harness: &Harness<'_, Page<T>>) -> Vec<String> {
    let shapes = harness.output().shapes.iter().map(|clipped| &clipped.shape);
    let texts = shapes.filter_map(|shape| {
        let Shape::Text(text) = shape else { return None };

        Some(text.galley.rows.iter().map(|row| row.text()).collect::<Vec<_>>().join("|"))
    });

    texts.collect()
}

#[test]
fn person_opens_person_screen() {
    let person = CatalogItem {
        id: TmdbId::new(7),
        kind: MediaKind::Person,
        title: String::from("Tim"),
        poster_path: Some(String::from("/p.jpg")),
        ..film(None)
    };

    let NavAction::OpenPerson { person } = nav_for_item(&person) else {
        panic!("expected OpenPerson");
    };

    assert_eq!(person.id, TmdbId::new(7));
    assert_eq!(person.name, "Tim");
    assert_eq!(person.profile_path.as_deref(), Some("/p.jpg"));
}

#[test]
fn movie_opens_media() {
    assert!(matches!(nav_for_item(&film(None)), NavAction::OpenMedia { .. }));
}

#[test]
fn a_poster_made_in_another_shape_than_its_tile_is_cropped() {
    let services = Services::test_with_db(Arc::new(db_block_on(Store::memory()).unwrap()));
    let backdrop = Poster::parse("https://image.tmdb.org/t/p/w780/a.jpg");

    for shape in SHAPES {
        let card = PluginCard { shape, poster: backdrop.clone(), ..plugin_card("0") };
        let tile = card.tile(&services);

        assert_eq!(tile.poster, Some(PosterRef::Tmdb("/a.jpg")), "{shape:?}");
        assert_eq!(tile.fit, Fit::Crop, "{shape:?}");
    }
}

#[test]
fn a_title_shows_its_year_and_its_vote() {
    let harness = page(SMALL_WINDOW, vec![film(Some(2021))], show_grid);

    let texts = painted_texts(&harness);

    assert!(["Dune", "2021", "7.9"].iter().all(|text| texts.iter().any(|painted| painted == text)), "{texts:?}");
}

#[test]
fn a_title_without_a_year_shows_a_dash() {
    let harness = page(SMALL_WINDOW, vec![film(None)], show_grid);

    assert!(painted_texts(&harness).iter().any(|text| text == "—"));
}

#[test]
fn a_card_shows_its_note_and_no_vote() {
    let noted = PluginCard { note: Some(String::from("Live")), ..plugin_card("0") };
    let harness = page(SMALL_WINDOW, vec![noted], show_grid);

    let mut texts = painted_texts(&harness);
    texts.retain(|text| !text.is_empty() && !text.chars().any(|letter| ('\u{e000}'..'\u{f8ff}').contains(&letter)));

    assert_eq!(texts, ["Card 0", "Live"]);
}

#[test]
fn a_card_without_a_note_has_nothing_under_its_title() {
    let harness = page(SMALL_WINDOW, cards(1, CardShape::Poster), show_grid);

    assert!(!painted_texts(&harness).iter().any(|text| text == "—"));
}

#[test]
fn a_long_note_is_cut_to_one_line() {
    for long in ["Seasons 1-12, every episode ".repeat(9), "Seasons".repeat(40)] {
        let noted = PluginCard { note: Some(long), ..plugin_card("0") };
        let harness = page(SMALL_WINDOW, vec![noted], show_grid);

        let texts = painted_texts(&harness);
        let note = texts.iter().find(|text| text.starts_with("Seasons")).unwrap();

        assert!(note.ends_with('…') && !note.contains('|'), "{note}");
        assert!(note.len() < 40, "{note} is wider than its tile");
    }
}

#[test]
fn the_first_card_gives_the_grid_its_shape() {
    let mixed: Vec<_> = cards(1, CardShape::Wide).into_iter().chain(cards(3, CardShape::Poster)).collect();

    let mixed = tiles(&page(DESKTOP, mixed, show_grid));

    assert_eq!(mixed, tiles(&page(DESKTOP, cards(4, CardShape::Wide), show_grid)));
}

#[test]
fn a_grid_of_any_shape_stays_on_the_screen() {
    for device in DEVICES {
        let Device { name, size, .. } = device;
        for shape in SHAPES {
            let harness = page(device, cards(30, shape), show_grid);

            let across = Rect::from_min_size(egui::Pos2::ZERO, size).expand(SLACK).x_range();
            let tiles = tiles(&harness);
            let is_inside = |tile: &Rect| across.contains(tile.left()) && across.contains(tile.right());
            assert!(tiles.iter().all(is_inside), "{shape:?} on {name}: {tiles:?}");
        }
    }
}

#[test]
fn tiles_of_any_shape_do_not_overlap() {
    for device in DEVICES {
        let Device { name, .. } = device;
        for shape in SHAPES {
            for show in [show_grid as Show<PluginCard>, show_shelf] {
                let tiles = tiles(&page(device, cards(12, shape), show));

                let overlaps = |(index, tile): (usize, &Rect)| {
                    tiles[index + 1..].iter().any(|other| other.shrink(SLACK).intersects(tile.shrink(SLACK)))
                };
                assert!(!tiles.iter().enumerate().any(overlaps), "{shape:?} on {name}: {tiles:?}");
            }
        }
    }
}

#[test]
fn a_phone_shows_fewer_wide_cards_in_a_row() {
    let in_a_row = SHAPES.map(|shape| {
        let tiles = tiles(&page(PHONE, cards(12, shape), show_grid));

        tiles.iter().filter(|tile| tile.y_range() == tiles[0].y_range()).count()
    });

    assert_eq!(in_a_row, [3, 2, 3]);
}

#[test]
fn a_shelf_on_a_phone_shows_that_it_scrolls() {
    for shape in SHAPES {
        let width = 393.0;
        let tiles = tiles(&page(Device { size: vec2(width, 851.0), ..PHONE }, cards(12, shape), show_shelf));

        let is_cut = |tile: &Rect| tile.left() < width - 8.0 && tile.right() > width;
        assert!(tiles.iter().any(is_cut), "{shape:?}: {tiles:?}");
    }
}

#[test]
fn a_title_and_a_card_with_a_poster_are_as_large() {
    for device in DEVICES {
        let Device { name, .. } = device;
        let of_title = tiles(&page(device, vec![film(None)], show_grid));
        let of_card = tiles(&page(device, cards(1, CardShape::Poster), show_grid));

        assert_eq!(of_title, of_card, "{name}");
    }
}

#[test]
fn pressing_a_tile_gives_its_item() {
    for show in [show_grid as Show<PluginCard>, show_shelf] {
        let mut harness = page(DESKTOP, cards(3, CardShape::Square), show);

        harness.get_by_label("Card 1").click();
        harness.run_steps(2);

        let pressed = harness.state().pressed.clone();
        assert_eq!(pressed, Some(TitleId::from(TitleRef::from(&plugin_card("1")))));
    }
}

#[test]
fn an_empty_shelf_has_no_heading() {
    let harness = page(SMALL_WINDOW, cards(0, CardShape::Poster), show_shelf);

    assert_eq!(painted_texts(&harness), [] as [String; 0]);
}
