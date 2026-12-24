//! Numbers for what plugins show, because a [`super::nav::Screen`] has to be `Copy`.

use cinebox_plugins::SectionId;

use crate::title::{PluginCard, TitleRef};

/// Stands for the same section or card for as long as the app runs, also while its plugin is turned off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct PageId(u32);

#[derive(Debug, Default)]
pub(crate) struct Pages {
    sections: Vec<(PageId, SectionId)>,
    /// Only those that were opened.
    cards: Vec<(PageId, PluginCard)>,
    next: u32,
}

impl Pages {
    /// The number of `section`, a new one the first time.
    pub(crate) fn number(&mut self, section: &SectionId) -> PageId {
        if let Some((page, _)) = self.sections.iter().find(|(_, known)| known == section) {
            return *page;
        }

        let page = self.next_page();
        self.sections.push((page, section.clone()));

        page
    }

    /// `None` when `page` does not stand for a section.
    #[must_use]
    pub(crate) fn section(&self, page: PageId) -> Option<&SectionId> {
        self.sections.iter().find(|(known, _)| *known == page).map(|(_, section)| section)
    }

    /// The number of `card`, a new one the first time. The card is kept as it is now, whatever it was before.
    pub(crate) fn number_card(&mut self, card: PluginCard) -> PageId {
        let known = self.cards.iter_mut().find(|(_, known)| TitleRef::from(known) == TitleRef::from(&card));
        if let Some((page, known)) = known {
            *known = card;
            return *page;
        }

        let page = self.next_page();
        self.cards.push((page, card));

        page
    }

    /// `None` when `page` does not stand for a card.
    #[must_use]
    pub(crate) fn card(&self, page: PageId) -> Option<&PluginCard> {
        self.cards.iter().find(|(known, _)| *known == page).map(|(_, card)| card)
    }

    fn next_page(&mut self) -> PageId {
        let page = PageId(self.next);
        self.next += 1;

        page
    }
}

#[cfg(test)]
impl PageId {
    pub(crate) const fn new(number: u32) -> Self {
        Self(number)
    }
}

#[cfg(test)]
mod tests {
    use cinebox_plugins::PluginId;

    use super::*;
    use crate::title::plugin_card;

    fn section(name: &str) -> SectionId {
        SectionId { plugin: PluginId::parse("com.example.tv").unwrap(), section: name.to_owned() }
    }

    #[test]
    fn a_section_keeps_its_number() {
        let mut pages = Pages::default();
        let channels = pages.number(&section("channels"));

        let films = pages.number(&section("films"));

        assert_ne!(films, channels);
        assert_eq!(pages.number(&section("channels")), channels);
        assert_eq!(pages.section(films), Some(&section("films")));
    }

    #[test]
    fn a_card_and_a_section_never_have_the_same_number() {
        let mut pages = Pages::default();

        let section = pages.number(&section("channels"));
        let card = pages.number_card(plugin_card("news"));

        assert_ne!(card, section);
        assert_eq!(pages.card(section), None);
    }

    #[test]
    fn a_card_opened_again_keeps_its_number_and_is_the_new_one() {
        let mut pages = Pages::default();
        let news = pages.number_card(plugin_card("news"));
        let sport = pages.number_card(plugin_card("sport"));
        let renamed = PluginCard { title: String::from("Evening news"), ..plugin_card("news") };

        let again = pages.number_card(renamed.clone());

        assert_eq!(again, news);
        assert_ne!(sport, news);
        assert_eq!(pages.card(news), Some(&renamed));
    }
}
