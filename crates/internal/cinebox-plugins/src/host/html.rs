//! Parsed HTML pages. JavaScript holds a page and refers to its elements by number, in document order.

use std::cell::Cell;
use std::collections::HashMap;
use std::iter;
use std::rc::Rc;

use ego_tree::NodeId;
use scraper::{ElementRef, Html, Selector};

use crate::MEBIBYTE;

const MAX_LIVE_BYTES: usize = 32 * MEBIBYTE;
const MAX_PAGE_BYTES: usize = 8 * MEBIBYTE;
const MAX_SELECTOR_BYTES: usize = 1_024;
const MAX_QUOTED_CHARS: usize = 100;

/// Texts are shown to the author of the plugin.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(super) enum HtmlError {
    #[error("the page is larger than 8 MB")]
    TooBig,

    #[error("too many parsed pages are kept at once")]
    TooManyPages,

    #[error("{0:?} is not a selector")]
    Selector(String),
}

/// Bytes of the pages JavaScript still holds.
#[derive(Debug, Clone, Default)]
pub(super) struct LiveBytes(Rc<Cell<usize>>);

#[derive(Debug)]
pub(super) struct Page {
    html: Html,
    elements: Vec<NodeId>,
    numbers: HashMap<NodeId, u32>,
    bytes: usize,
    live: LiveBytes,
}

/// Where to look from an element.
#[derive(Debug, Clone, Copy)]
pub(super) enum Step {
    Parent,
    Next,
    Previous,
}

impl Page {
    pub(super) fn parse(text: &str, live: &LiveBytes) -> Result<Self, HtmlError> {
        if text.len() > MAX_PAGE_BYTES {
            return Err(HtmlError::TooBig);
        }

        // Parsed pages take memory outside the JavaScript limit, so their sources are counted instead.
        let total = live.0.get() + text.len();

        if total > MAX_LIVE_BYTES {
            return Err(HtmlError::TooManyPages);
        }

        let html = Html::parse_document(text);
        let elements: Vec<NodeId> = html.root_element().descendent_elements().map(|element| element.id()).collect();
        let numbers = (0..).zip(&elements).map(|(number, id)| (*id, number)).collect();
        live.0.set(total);

        Ok(Self { html, elements, numbers, bytes: text.len(), live: live.clone() })
    }

    fn element(&self, number: u32) -> Option<ElementRef<'_>> {
        let id = self.elements.get(usize::try_from(number).ok()?)?;
        self.html.tree.get(*id).and_then(ElementRef::wrap)
    }

    fn number(&self, element: ElementRef<'_>) -> Option<u32> {
        self.numbers.get(&element.id()).copied()
    }

    /// Elements below `number` that match.
    pub(super) fn select_all(&self, number: u32, selector: &str) -> Result<Vec<u32>, HtmlError> {
        let parsed = parse_selector(selector)?;

        let Some(element) = self.element(number) else { return Ok(Vec::new()) };

        Ok(element.select(&parsed).filter_map(|found| self.number(found)).collect())
    }

    /// The first element below `number` that matches.
    pub(super) fn select_first(&self, number: u32, selector: &str) -> Result<Option<u32>, HtmlError> {
        let parsed = parse_selector(selector)?;

        let Some(element) = self.element(number) else { return Ok(None) };

        Ok(element.select(&parsed).next().and_then(|found| self.number(found)))
    }

    /// The element itself or the nearest one around it that matches.
    pub(super) fn closest(&self, number: u32, selector: &str) -> Result<Option<u32>, HtmlError> {
        let parsed = parse_selector(selector)?;

        let Some(element) = self.element(number) else { return Ok(None) };

        let around = element.ancestors().filter_map(ElementRef::wrap);
        let found = iter::once(element).chain(around).find(|candidate| parsed.matches(candidate));

        Ok(found.and_then(|found| self.number(found)))
    }

    pub(super) fn step(&self, number: u32, step: Step) -> Option<u32> {
        let element = self.element(number)?;
        let found = match step {
            Step::Parent => element.parent().and_then(ElementRef::wrap),
            Step::Next => element.next_siblings().find_map(ElementRef::wrap),
            Step::Previous => element.prev_siblings().find_map(ElementRef::wrap),
        };

        self.number(found?)
    }

    pub(super) fn children(&self, number: u32) -> Vec<u32> {
        let Some(element) = self.element(number) else { return Vec::new() };

        element.child_elements().filter_map(|child| self.number(child)).collect()
    }

    pub(super) fn name(&self, number: u32) -> Option<String> {
        self.element(number).map(|element| element.value().name().to_owned())
    }

    pub(super) fn attributes(&self, number: u32) -> Vec<(String, String)> {
        let Some(element) = self.element(number) else { return Vec::new() };

        element.value().attrs().map(|(name, value)| (name.to_owned(), value.to_owned())).collect()
    }

    pub(super) fn attribute(&self, number: u32, name: &str) -> Option<String> {
        self.element(number)?.attr(name).map(str::to_owned)
    }

    pub(super) fn text(&self, number: u32) -> String {
        self.element(number).map(|element| element.text().collect()).unwrap_or_default()
    }

    pub(super) fn inner_html(&self, number: u32) -> String {
        self.element(number).map(|element| element.inner_html()).unwrap_or_default()
    }

    pub(super) fn outer_html(&self, number: u32) -> String {
        self.element(number).map(|element| element.html()).unwrap_or_default()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.live.0.set(self.live.0.get().saturating_sub(self.bytes));
    }
}

fn parse_selector(selector: &str) -> Result<Selector, HtmlError> {
    // The parser is recursive: a longer selector could nest deep enough to run out of stack.
    let is_short = selector.len() <= MAX_SELECTOR_BYTES;
    let parsed = if is_short { Selector::parse(selector).ok() } else { None };

    parsed.ok_or_else(|| HtmlError::Selector(selector.chars().take(MAX_QUOTED_CHARS).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "<title>TV</title><ul id=list><li class='a b'>One<li data-id=2>Two <b>bold</b></ul><p>end";

    fn page() -> Page {
        Page::parse(PAGE, &LiveBytes::default()).unwrap()
    }

    #[test]
    fn elements_are_found_by_selectors() {
        let page = page();
        let items = page.select_all(0, "ul > li").unwrap();
        let bold = page.select_first(items[1], "b").unwrap().unwrap();

        assert_eq!(items.len(), 2);
        assert_eq!(page.select_first(0, "li").unwrap(), Some(items[0]));
        assert_eq!(page.text(items[1]), "Two bold");
        assert_eq!(page.attribute(items[1], "data-id").as_deref(), Some("2"));
        assert_eq!(page.outer_html(bold), "<b>bold</b>");
        assert_eq!(page.inner_html(items[0]), "One");
        assert_eq!(page.name(0).as_deref(), Some("html"));
    }

    #[test]
    fn a_wrong_selector_is_an_error() {
        let page = page();

        assert!(matches!(page.select_all(0, "li["), Err(HtmlError::Selector(_))));
    }

    #[test]
    fn neighbours_are_reached() {
        let page = page();
        let items = page.select_all(0, "li").unwrap();
        let list = page.closest(items[1], "#list").unwrap().unwrap();

        assert_eq!(page.closest(items[1], "li").unwrap(), Some(items[1]));
        assert_eq!(page.children(list), items);
        assert_eq!(page.step(items[0], Step::Next), Some(items[1]));
        assert_eq!(page.step(items[1], Step::Previous), Some(items[0]));
        assert_eq!(page.step(items[0], Step::Parent), Some(list));
        assert_eq!(page.step(0, Step::Parent), None);
    }

    #[test]
    fn dropped_pages_free_their_share() {
        let live = LiveBytes::default();
        let text = " ".repeat(MAX_PAGE_BYTES);
        let mut pages: Vec<Page> = (0..4).map(|_| Page::parse(&text, &live).unwrap()).collect();

        assert_eq!(Page::parse("<p>", &live).unwrap_err(), HtmlError::TooManyPages);

        pages.pop();

        assert!(Page::parse("<p>", &live).is_ok());
    }

    #[test]
    fn a_page_over_the_limit_is_refused() {
        let text = " ".repeat(MAX_PAGE_BYTES + 1);

        assert_eq!(Page::parse(&text, &LiveBytes::default()).unwrap_err(), HtmlError::TooBig);
    }

    #[test]
    fn the_longest_selector_fits_the_stack_of_a_plugin() {
        let nested = [":not(".repeat(170), "a".to_owned(), ")".repeat(170)].concat();
        let thread = std::thread::Builder::new().stack_size(crate::runtime::STACK_BYTES / 2);
        let parsed = thread.spawn(move || parse_selector(&nested).is_ok()).unwrap().join();

        assert!(parsed.is_ok());
    }
}
