//! A section that a plugin adds to the menu.
//!
//! The sections opened last are kept, so that coming back to one shows it as it was left.

mod card;
mod filters;
mod load;
mod shelves;
mod state;

use cinebox_plugins::SectionId;
use egui::Ui;

use crate::app::nav::NavAction;
use crate::services::Services;
use crate::services::plugins::Plugins;
use crate::theme::Theme;
use state::SectionState;

/// How many sections are kept, the one on the screen included.
const MAX_SECTIONS: usize = 8;

/// The most cards in all sections that are kept. The one on the screen stays however many it has.
const MAX_CARDS: usize = 5_000;

#[derive(Default)]
pub(crate) struct PluginSectionScreen {
    /// The one shown last is the last.
    sections: Vec<SectionState>,

    /// Whether the last of them is on the screen.
    is_shown: bool,
}

impl PluginSectionScreen {
    pub(crate) fn ui(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme, id: &SectionId) -> Option<NavAction> {
        let Some(entry) = svc.plugins.section(id) else {
            // Its plugin was removed or turned off.
            self.hide();
            return None;
        };

        if !self.is_showing(id) {
            self.hide();
            self.show(id);
        }

        let section = self.sections.last_mut()?;

        section.ui(ui, svc, theme, &entry.title)
    }

    /// Another screen is shown instead: nothing is loaded for this one any more.
    pub(crate) fn hide(&mut self) {
        if !self.is_shown {
            return;
        }

        self.is_shown = false;

        if let Some(section) = self.sections.last_mut() {
            section.leave();
        }
    }

    /// Drops the sections that no plugin has any more.
    pub(crate) fn forget_lost(&mut self, plugins: &Plugins) {
        let is_lost = |section: &SectionState| plugins.section(section.id()).is_none();

        if self.sections.last().is_some_and(is_lost) {
            self.hide();
        }

        self.sections.retain(|section| !is_lost(section));
    }

    fn is_showing(&self, id: &SectionId) -> bool {
        self.is_shown && self.sections.last().is_some_and(|section| section.is(id))
    }

    fn show(&mut self, id: &SectionId) {
        let known = self.sections.iter().position(|section| section.is(id));
        let mut section = known.map_or_else(|| SectionState::new(id.clone()), |index| self.sections.remove(index));
        section.enter();

        self.sections.push(section);
        self.is_shown = true;
        self.drop_oldest();
    }

    fn drop_oldest(&mut self) {
        let mut room = MAX_CARDS;

        let fitting = self.sections.iter().rev().take(MAX_SECTIONS).take_while(|section| {
            let is_fitting = section.card_count() <= room;
            room = room.saturating_sub(section.card_count());

            is_fitting
        });

        let kept = fitting.count().max(1);
        self.sections.drain(..self.sections.len() - kept);
    }
}

#[cfg(test)]
mod tests {
    use cinebox_plugins::PluginId;

    use super::*;

    fn section(number: usize) -> SectionId {
        SectionId { plugin: PluginId::parse("test.films").unwrap(), section: number.to_string() }
    }

    /// Which of the sections with these numbers of cards are kept after another one was opened.
    fn kept_of(card_counts: &[usize]) -> Vec<String> {
        let kept = card_counts.iter().enumerate();
        let sections = kept.map(|(number, count)| SectionState::with_cards(section(number), *count)).collect();
        let mut screen = PluginSectionScreen { sections, is_shown: true };

        screen.hide();
        screen.show(&section(card_counts.len()));

        let all = (0..=card_counts.len()).map(section);
        let still_there = all.filter(|id| screen.sections.iter().any(|section| section.is(id)));

        still_there.map(|id| id.section).collect()
    }

    #[test]
    fn only_the_sections_opened_last_are_kept() {
        let kept = kept_of(&[1; 9]);

        assert_eq!(kept, ["2", "3", "4", "5", "6", "7", "8", "9"]);
    }

    #[test]
    fn long_sections_push_out_those_opened_before_them() {
        let kept = kept_of(&[10, 3_000, 10, 3_000]);

        assert_eq!(kept, ["2", "3", "4"]);
    }

    #[test]
    fn a_section_opened_again_stays_however_long_it_is() {
        let long = SectionState::with_cards(section(0), 2 * MAX_CARDS);
        let mut screen = PluginSectionScreen { sections: vec![long], is_shown: false };

        screen.show(&section(0));

        assert_eq!(screen.sections.len(), 1);
        assert_eq!(screen.sections[0].card_count(), 2 * MAX_CARDS);
    }
}
