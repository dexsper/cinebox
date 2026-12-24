//! What shelves and grids show as tiles.

use cinebox_core::{CatalogItem, CreditPerson, MediaKind};
use cinebox_plugins::CardShape;
use egui::Ui;

use crate::app::nav::NavAction;
use crate::services::Services;
use crate::theme::Theme;
use crate::title::{PluginCard, PosterRef, TitleCard, TitleRef};
use crate::widgets::poster::{self, Caption, Fit, Tile, TileLook};

/// Something a shelf or a grid shows as a tile.
pub(crate) trait Tiled {
    /// Tells it from the others, and names it to the lists and the history.
    fn id(&self) -> TitleRef<'_>;

    /// The shape its own picture was made in.
    fn shape(&self) -> CardShape;

    /// What a screen reader calls it while it is out of view.
    fn name(&self) -> &str;

    /// What the tile shows. Asked only for a tile near the view, so an item may have its details loaded by this.
    fn tile<'a>(&'a self, svc: &'a Services) -> Tile<'a>;

    /// What pressing the tile does.
    fn open(&self) -> NavAction;
}

impl Tiled for CatalogItem {
    fn id(&self) -> TitleRef<'_> {
        TitleRef::from(self)
    }

    fn shape(&self) -> CardShape {
        CardShape::Poster
    }

    fn name(&self) -> &str {
        &self.title
    }

    fn tile<'a>(&'a self, _svc: &'a Services) -> Tile<'a> {
        Tile {
            title: &self.title,
            caption: Caption::Year(self.year),
            vote: self.vote,
            poster: self.poster_path.as_deref().map(PosterRef::Tmdb),
            fit: Fit::of(self.id()),
            is_awaited: false,
        }
    }

    fn open(&self) -> NavAction {
        nav_for_item(self)
    }
}

impl Tiled for PluginCard {
    fn id(&self) -> TitleRef<'_> {
        TitleRef::from(self)
    }

    fn shape(&self) -> CardShape {
        self.shape
    }

    fn name(&self) -> &str {
        &self.title
    }

    fn tile<'a>(&'a self, _svc: &'a Services) -> Tile<'a> {
        Tile {
            title: &self.title,
            caption: Caption::Note(self.note.as_deref()),
            vote: None,
            poster: self.poster(),
            fit: Fit::of(self.id()),
            is_awaited: false,
        }
    }

    fn open(&self) -> NavAction {
        NavAction::OpenCard { plugin: self.plugin.clone(), card: Box::new(self.to_card()) }
    }
}

impl<T: Tiled> Tiled for TitleCard<T> {
    fn id(&self) -> TitleRef<'_> {
        match self {
            Self::Tmdb(title) => title.id(),
            Self::Plugin(card) => card.id(),
        }
    }

    fn shape(&self) -> CardShape {
        match self {
            Self::Tmdb(title) => title.shape(),
            Self::Plugin(card) => card.shape(),
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Tmdb(title) => title.name(),
            Self::Plugin(card) => card.name(),
        }
    }

    fn tile<'a>(&'a self, svc: &'a Services) -> Tile<'a> {
        match self {
            Self::Tmdb(title) => title.tile(svc),
            Self::Plugin(card) => card.tile(svc),
        }
    }

    fn open(&self) -> NavAction {
        match self {
            Self::Tmdb(title) => title.open(),
            Self::Plugin(card) => card.open(),
        }
    }
}

/// The shape of a section of a plugin, where all tiles are in that of the first one.
#[must_use]
pub(super) fn shape_of(items: &[impl Tiled]) -> CardShape {
    items.first().map(Tiled::shape).unwrap_or_default()
}

/// The tile of `item` with its marks; `true` when it was pressed.
pub(super) fn show(ui: &mut Ui, svc: &Services, theme: &Theme, item: &impl Tiled, look: TileLook<'_>) -> bool {
    poster::tile(ui, theme, item.name(), look, || (item.tile(svc), svc.tile_marks(item.id())))
}

/// The page of a title or of a person.
#[must_use]
fn nav_for_item(item: &CatalogItem) -> NavAction {
    if item.kind != MediaKind::Person {
        return NavAction::OpenMedia { item: item.clone() };
    }

    NavAction::OpenPerson {
        person: CreditPerson {
            id: item.id,
            name: item.title.clone(),
            role: String::new(),
            profile_path: item.poster_path.clone(),
        },
    }
}

#[cfg(test)]
mod tests;
