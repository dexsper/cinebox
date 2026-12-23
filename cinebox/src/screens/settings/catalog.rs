//! The categories of the drawer.

use super::category::Category;
use super::general::General;
use super::parser::Parser;
use super::player::Player;
use super::plugins::PluginPages;
use super::tmdb::Tmdb;
use super::torrserver::TorrServer;
use crate::app::nav::SettingsPage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CategoryId {
    General,
    Player,
    Parser,
    TorrServer,
    Tmdb,
    Plugins,
}

#[derive(Default)]
pub(super) struct Categories {
    general: General,
    player: Player,
    parser: Parser,
    torrserver: TorrServer,
    tmdb: Tmdb,
    plugins: PluginPages,
}

impl From<SettingsPage> for CategoryId {
    fn from(page: SettingsPage) -> Self {
        match page {
            SettingsPage::General => Self::General,
            SettingsPage::Parser => Self::Parser,
            SettingsPage::TorrServer => Self::TorrServer,
            SettingsPage::Tmdb => Self::Tmdb,
            SettingsPage::Plugins => Self::Plugins,
        }
    }
}

impl Categories {
    /// In the order of the list.
    pub(super) fn all(&mut self) -> [&mut dyn Category; 6] {
        let Self { general, player, parser, torrserver, tmdb, plugins } = self;

        [general, player, parser, torrserver, tmdb, plugins]
    }

    /// `None` for a category that [`Self::all`] does not list.
    pub(super) fn get(&mut self, id: CategoryId) -> Option<&mut dyn Category> {
        self.all().into_iter().find(|category| category.entry().id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_has_an_id_and_a_key_of_its_own() {
        let mut categories = Categories::default();
        let entries = categories.all().map(|category| category.entry());

        for (index, entry) in entries.iter().enumerate() {
            for other in &entries[index + 1..] {
                assert_ne!(entry.id, other.id);
                assert_ne!(entry.key, other.key);
            }
        }
    }
}
