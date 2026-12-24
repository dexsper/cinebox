//! What the app and a section tell each other. Answers are checked here once and trusted after.

mod card;
mod poster;

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::answer::{Field, Mistake, read_list, read_object, refuse_repeated, take};
use crate::manifest::tree::Tree;
use crate::manifest::{Filter, PluginId, schema};
use crate::runtime::CallError;
use card::read_card;

pub(crate) use card::CardRules;
pub use card::{Card, CardId, CardPlay, CardShape, TitleKind};
pub use poster::{PictureHash, Poster};

const MAX_CARDS: usize = 1_000;
const MAX_SHELVES: usize = 50;
const MAX_SHELF_CARDS: usize = 100;
const MAX_FILTERS: usize = 50;
const MAX_FILTER_OPTIONS: usize = 1_000;

/// Many sites know their films only by an address, so it is long enough for one.
const MAX_ID_CHARS: usize = 1_000;
const MAX_TEXT_CHARS: usize = 500;

const MAX_AGE: Duration = Duration::from_hours(30 * 24);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SectionId {
    pub plugin: PluginId,

    /// Id of the section inside the plugin.
    pub section: String,
}

/// Which cards of a section the app wants.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SectionRequest {
    /// Starts at 1.
    pub page: u32,

    /// Ids of the chosen options by the id of the filter.
    pub filter: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SectionPage {
    pub content: SectionContent,

    /// How long the page may be shown again without asking the plugin, at most 30 days. `None` when it did not say.
    pub max_age: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SectionContent {
    /// No card is there twice, but another page may have it again. A page may be empty and still have a next one.
    Grid { cards: Vec<Card>, has_more: bool },

    /// The whole section at once: there are no more pages.
    Shelves(Vec<CardShelf>),
}

/// No card is there twice, but another shelf may have it too.
#[derive(Clone, PartialEq)]
pub struct CardShelf {
    /// Differs from the ids of the other shelves.
    pub id: String,

    pub title: String,

    pub cards: Vec<Card>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PageAnswer {
    has_more: Field<bool>,
    max_age: Field<f64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ShelfAnswer {
    id: Field<String>,
    title: Field<String>,
}

impl fmt::Debug for CardShelf {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The id may be an address, as that of a card.
        formatter.debug_struct("CardShelf").field("cards", &self.cards).finish_non_exhaustive()
    }
}

fn read_card_list(
    items: Value,
    limit: usize,
    rules: &CardRules<'_, impl Fn(&Url) -> bool>,
) -> Result<Vec<Card>, Mistake> {
    let cards = read_list(items, limit, |entry| read_card(entry, rules))?;
    refuse_repeated(cards.iter().map(|card| &card.id))?;

    Ok(cards)
}

fn read_items(
    items: Option<Value>,
    limit: usize,
    rules: &CardRules<'_, impl Fn(&Url) -> bool>,
) -> Result<Vec<Card>, Mistake> {
    let items = items.ok_or(Mistake::Missing("items"))?;

    read_card_list(items, limit, rules).map_err(|mistake| mistake.in_field("items"))
}

fn read_shelf(mut answer: Value, rules: &CardRules<'_, impl Fn(&Url) -> bool>) -> Result<CardShelf, Mistake> {
    let items = take(&mut answer, "items");
    let fields: ShelfAnswer = read_object(&answer)?;

    Ok(CardShelf {
        id: fields.id.short_id(MAX_ID_CHARS)?,
        title: fields.title.text("title", MAX_TEXT_CHARS)?.ok_or(Mistake::Missing("title"))?,
        cards: read_items(items, MAX_SHELF_CARDS, rules)?,
    })
}

fn read_shelves(answer: Value, rules: &CardRules<'_, impl Fn(&Url) -> bool>) -> Result<Vec<CardShelf>, Mistake> {
    let shelves = read_list(answer, MAX_SHELVES, |entry| read_shelf(entry, rules))?;
    refuse_repeated(shelves.iter().map(|shelf| shelf.id.as_str()))?;

    Ok(shelves)
}

fn read_max_age(max_age: Field<f64>) -> Result<Option<Duration>, Mistake> {
    let Some(seconds) = max_age.optional("maxAge")? else { return Ok(None) };

    if seconds < 0.0 {
        return Err(Mistake::Wrong("maxAge"));
    }

    // Longer ones do not even fit into a duration, or into a moment counted from now.
    let seconds = seconds.min(MAX_AGE.as_secs_f64());
    Ok(Some(Duration::from_secs_f64(seconds)))
}

fn read_fields(mut answer: Value, rules: &CardRules<'_, impl Fn(&Url) -> bool>) -> Result<SectionPage, Mistake> {
    let items = take(&mut answer, "items");
    let shelves = take(&mut answer, "shelves");
    let fields: PageAnswer = read_object(&answer)?;
    let has_more = fields.has_more.optional("hasMore")?.unwrap_or_default();
    let max_age = read_max_age(fields.max_age)?;

    let content = match (items, shelves) {
        (Some(_), Some(_)) => return Err(Mistake::ItemsWithShelves),
        (None, Some(_)) if has_more => return Err(Mistake::MoreShelves),
        (None, Some(shelves)) => {
            let shelves = read_shelves(shelves, rules).map_err(|mistake| mistake.in_field("shelves"))?;

            SectionContent::Shelves(shelves)
        }
        (items, None) => SectionContent::Grid { cards: read_items(items, MAX_CARDS, rules)?, has_more },
    };

    Ok(SectionPage { content, max_age })
}

pub(crate) fn read_page(answer: Value, rules: &CardRules<'_, impl Fn(&Url) -> bool>) -> Result<SectionPage, CallError> {
    read_fields(answer, rules).map_err(|mistake| mistake.into_error("page of cards"))
}

fn refuse_long_filters(filters: &[Filter]) -> Result<(), Mistake> {
    if filters.len() > MAX_FILTERS {
        return Err(Mistake::TooMany(MAX_FILTERS));
    }

    for (index, filter) in filters.iter().enumerate() {
        if filter.options.len() > MAX_FILTER_OPTIONS {
            return Err(Mistake::TooMany(MAX_FILTER_OPTIONS).in_field("options").in_entry(index));
        }
    }

    Ok(())
}

fn read_filter_list(answer: &Value) -> Result<Vec<Filter>, Mistake> {
    let tree = Tree::deserialize(answer).map_err(|_| Mistake::NotAList)?;
    let filters = schema::read_computed_filters(&tree).map_err(|problem| Mistake::InFilters(Box::new(problem)))?;

    // A manifest needs no such limits, because its size is limited as a whole.
    refuse_long_filters(&filters)?;

    Ok(filters)
}

/// The filters a plugin computed, by the rules for those of a manifest.
pub(crate) fn read_filters(answer: &Value) -> Result<Vec<Filter>, CallError> {
    read_filter_list(answer).map_err(|mistake| mistake.into_error("list of filters"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::registry::Origin;

    fn read(answer: Value) -> Result<SectionPage, CallError> {
        read_page(answer, &CardRules { origin: Origin::default(), sources: &[], can_show: |_: &Url| true })
    }

    fn reason(answer: Value) -> String {
        let Err(CallError::WrongAnswer { what: "page of cards", reason }) = read(answer) else {
            panic!("the page must be refused")
        };

        reason
    }

    fn filters_reason(answer: &Value) -> String {
        let Err(CallError::WrongAnswer { what: "list of filters", reason }) = read_filters(answer) else {
            panic!("the filters must be refused")
        };

        reason
    }

    fn numbered(index: usize) -> Value {
        json!({ "id": index.to_string(), "title": "Film" })
    }

    fn many(count: usize) -> Vec<Value> {
        (0..count).map(numbered).collect()
    }

    fn card(index: usize) -> Card {
        Card {
            id: CardId::Own(index.to_string()),
            title: Some("Film".to_owned()),
            poster: None,
            shape: CardShape::Poster,
            note: None,
            play: None,
            origin: Origin::default(),
        }
    }

    fn tmdb(kind: &str) -> Value {
        json!({ "tmdb": { "kind": kind, "id": 603 } })
    }

    fn shelf(id: &str, items: &[Value]) -> Value {
        json!({ "id": id, "title": "Shelf", "items": items })
    }

    fn filter(options: &[Value]) -> Value {
        json!({ "id": "genre", "title": { "en": "Genre" }, "options": options })
    }

    fn numbered_filter(index: usize) -> Value {
        json!({ "id": index.to_string(), "title": "Genre", "options": [] })
    }

    fn option() -> Value {
        json!({ "id": "7", "title": "News" })
    }

    #[test]
    fn a_list_of_cards_is_the_last_page_of_a_grid() {
        let page = read(json!({ "items": [numbered(0), numbered(1)] }));

        let content = SectionContent::Grid { cards: vec![card(0), card(1)], has_more: false };
        assert_eq!(page, Ok(SectionPage { content, max_age: None }));
    }

    #[test]
    fn a_page_may_have_a_next_one_and_an_age() {
        let page = read(json!({ "items": [], "hasMore": true, "maxAge": 1.5 }));

        let content = SectionContent::Grid { cards: Vec::new(), has_more: true };
        assert_eq!(page, Ok(SectionPage { content, max_age: Some(Duration::from_millis(1_500)) }));
    }

    #[test]
    fn shelves_are_read_with_their_cards() {
        let shelves = json!([shelf("new", &[numbered(0)]), shelf("best", &[])]);

        let page = read(json!({ "shelves": shelves, "hasMore": false, "maxAge": 60 }));

        let title = "Shelf".to_owned();
        let new = CardShelf { id: "new".to_owned(), title: title.clone(), cards: vec![card(0)] };
        let best = CardShelf { id: "best".to_owned(), title, cards: Vec::new() };
        let content = SectionContent::Shelves(vec![new, best]);
        assert_eq!(page, Ok(SectionPage { content, max_age: Some(Duration::from_mins(1)) }));
    }

    #[test]
    fn an_answer_without_cards_is_refused() {
        for (answer, expected) in [
            (Value::Null, "it is not an object"),
            (json!([numbered(0)]), "it is not an object"),
            (json!({ "hasMore": true }), "`items` is missing"),
            (json!({ "items": {} }), "`items`: it is not a list"),
        ] {
            assert_eq!(reason(answer), expected);
        }
    }

    #[test]
    fn cards_and_shelves_at_once_are_refused() {
        let refused = reason(json!({ "items": [], "shelves": [] }));

        assert_eq!(refused, "`items` cannot go with `shelves`");
    }

    #[test]
    fn shelves_have_no_next_page() {
        let refused = reason(json!({ "shelves": [], "hasMore": true }));

        assert_eq!(refused, "`shelves` have no more pages, so `hasMore` cannot be true");
    }

    #[test]
    fn an_error_leads_to_the_card() {
        let shelves = json!([shelf("new", &[]), shelf("best", &[numbered(0), json!({ "id": "1" })])]);

        let refused = reason(json!({ "shelves": shelves }));

        assert_eq!(refused, "`shelves`: entry 1: `items`: entry 1: `title` is missing");
    }

    #[test]
    fn a_card_that_is_there_twice_is_refused() {
        let refused = reason(json!({ "items": [tmdb("movie"), numbered(1), tmdb("movie")] }));

        assert_eq!(refused, "`items`: entry 2: another entry has the same `id`");
    }

    #[test]
    fn one_number_of_a_film_a_series_and_a_plugin_is_three_cards() {
        let page = read(json!({ "items": [tmdb("movie"), tmdb("tv"), numbered(603)] }));

        assert!(page.is_ok(), "{page:?}");
    }

    #[test]
    fn a_card_may_be_on_two_shelves() {
        let page = read(json!({ "shelves": [shelf("new", &[numbered(0)]), shelf("best", &[numbered(0)])] }));

        assert!(page.is_ok(), "{page:?}");
    }

    #[test]
    fn a_shelf_that_is_there_twice_is_refused() {
        let refused = reason(json!({ "shelves": [shelf("new", &[]), shelf("new", &[])] }));

        assert_eq!(refused, "`shelves`: entry 1: another entry has the same `id`");
    }

    #[test]
    fn a_shelf_needs_an_id_a_title_and_cards() {
        for (shelf, expected) in [
            (json!({ "title": "New", "items": [] }), "`shelves`: entry 0: `id` is missing"),
            (json!({ "id": "new", "items": [] }), "`shelves`: entry 0: `title` is missing"),
            (json!({ "id": "new", "title": "New" }), "`shelves`: entry 0: `items` is missing"),
        ] {
            assert_eq!(reason(json!({ "shelves": [shelf] })), expected);
        }
    }

    #[test]
    fn the_most_cards_allowed_are_read() {
        let page = read(json!({ "items": many(MAX_CARDS) })).unwrap();

        let SectionContent::Grid { cards, .. } = page.content else { panic!("it must be a grid") };
        assert_eq!(cards.len(), MAX_CARDS);
    }

    #[test]
    fn too_many_cards_are_refused() {
        let long_shelf = shelf("new", &many(MAX_SHELF_CARDS + 1));

        let grid = reason(json!({ "items": many(MAX_CARDS + 1) }));
        let shelves = reason(json!({ "shelves": [long_shelf] }));

        assert_eq!(grid, "`items`: it has more than 1000 entries");
        assert_eq!(shelves, "`shelves`: entry 0: `items`: it has more than 100 entries");
    }

    #[test]
    fn too_many_shelves_are_refused() {
        let shelves: Vec<Value> = (0..=MAX_SHELVES).map(|index| shelf(&index.to_string(), &[])).collect();

        let refused = reason(json!({ "shelves": shelves }));

        assert_eq!(refused, "`shelves`: it has more than 50 entries");
    }

    #[test]
    fn an_age_below_zero_is_refused() {
        let refused = reason(json!({ "items": [], "maxAge": -1 }));

        assert_eq!(refused, "`maxAge` has a wrong value");
    }

    #[test]
    fn an_endless_age_becomes_the_longest_one() {
        let page = read(json!({ "items": [], "maxAge": 1e300 })).unwrap();

        assert_eq!(page.max_age, Some(MAX_AGE));
    }

    #[test]
    fn filters_and_options_that_are_there_twice_are_refused() {
        let filters = filters_reason(&json!([filter(&[]), filter(&[])]));
        let options = filters_reason(&json!([filter(&[option(), option()])]));

        assert_eq!(filters, "`filters.1.id`: another entry has the same `id`");
        assert_eq!(options, "`filters.0.options.1.id`: another entry has the same `id`");
    }

    #[test]
    fn computed_filters_are_read_as_in_a_manifest() {
        let answer = json!([filter(&[option()])]);

        let filters = read_filters(&answer).unwrap();

        let expected: Vec<Filter> = serde_json::from_value(answer).unwrap();
        assert_eq!(filters, expected);
    }

    #[test]
    fn wrong_filters_are_refused_with_the_first_mistake() {
        let long = "a".repeat(65);

        for (answer, expected) in [
            (Value::Null, "`filters` must be an array"),
            (json!([{ "id": "genre", "title": "Genre" }, 1]), "`filters.0.options` is missing"),
            (
                json!([{ "id": long, "title": "Genre", "options": [] }]),
                "`filters.0.id` must be a text of 1 to 64 characters",
            ),
            (json!([filter(&[json!({ "id": "7" })])]), "`filters.0.options.0.title` is missing"),
        ] {
            assert_eq!(filters_reason(&answer), expected);
        }
    }

    #[test]
    fn too_many_filters_or_options_are_refused() {
        let many_filters: Vec<Value> = (0..=MAX_FILTERS).map(numbered_filter).collect();
        let many_options = filter(&many(MAX_FILTER_OPTIONS + 1));

        assert_eq!(filters_reason(&json!(many_filters)), "it has more than 50 entries");
        assert_eq!(
            filters_reason(&json!([numbered_filter(0), many_options])),
            "entry 1: `options`: it has more than 1000 entries"
        );
    }
}
