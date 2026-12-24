//! What a source is asked for, and what it says when it has it.

use std::fmt;

use serde::Serialize;
use serde_json::Value;

use crate::answer::Mistake;
use crate::runtime::CallError;

/// What the app knows about a film, a series or a card of a plugin.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_field_names, reason = "the names a plugin gets")]
pub struct Title {
    /// The one in [`crate::CardId::Own`]. Only for the plugin the card is from: to others it says nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,

    /// `None` for a card TMDB does not know.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<u32>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,

    pub title: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_title: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,

    /// `None` for a film.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seasons: Option<Vec<Season>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Season {
    pub number: u32,
}

#[derive(Clone, PartialEq)]
pub struct FoundTitle {
    pub title: Title,

    /// What `match` gave, for `releases` to take back.
    pub data: Value,
}

impl fmt::Debug for Title {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // What the user looks for is nobody's business, and the id may be an address with a token.
        formatter.debug_struct("Title").finish_non_exhaustive()
    }
}

impl fmt::Debug for FoundTitle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // As in `Title`, and the data of a plugin may hold a token too.
        formatter.debug_struct("FoundTitle").finish_non_exhaustive()
    }
}

/// `None` when the source does not have the title.
pub(crate) fn read_match(title: &Title, answer: Value) -> Result<Option<FoundTitle>, CallError> {
    if matches!(answer, Value::Null | Value::Bool(false)) {
        return Ok(None);
    }

    let Value::Object(mut fields) = answer else { return Err(Mistake::NotAnObject.into_error("match")) };

    let data = fields.remove("data").unwrap_or_default();
    Ok(Some(FoundTitle { title: title.clone(), data }))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn film() -> Title {
        Title {
            id: None,
            tmdb_id: Some(603),
            imdb_id: None,
            title: "The Matrix".to_owned(),
            original_title: None,
            year: None,
            seasons: None,
        }
    }

    #[test]
    fn a_plugin_gets_a_title_without_what_is_not_known() {
        let sent = serde_json::to_value(film()).unwrap();

        assert_eq!(sent, json!({ "tmdbId": 603, "title": "The Matrix" }));
    }

    #[test]
    fn a_plugin_gets_its_own_card_with_the_id_it_gave() {
        let card = Title { id: Some("news-24".to_owned()), tmdb_id: None, title: "News 24".to_owned(), ..film() };

        let sent = serde_json::to_value(card).unwrap();

        assert_eq!(sent, json!({ "id": "news-24", "title": "News 24" }));
    }

    #[test]
    fn a_plugin_gets_a_series_with_its_seasons() {
        let series = Title {
            id: None,
            tmdb_id: Some(1_399),
            imdb_id: Some("tt0944947".to_owned()),
            title: "Игра престолов".to_owned(),
            original_title: Some("Game of Thrones".to_owned()),
            year: Some(2_011),
            seasons: Some(vec![Season { number: 1 }]),
        };

        let sent = serde_json::to_value(series).unwrap();

        let expected = json!({
            "tmdbId": 1_399,
            "imdbId": "tt0944947",
            "title": "Игра престолов",
            "originalTitle": "Game of Thrones",
            "year": 2_011,
            "seasons": [{ "number": 1 }],
        });
        assert_eq!(sent, expected);
    }

    #[test]
    fn false_means_that_the_title_is_not_there() {
        let found = read_match(&film(), Value::Bool(false));

        assert_eq!(found, Ok(None));
    }

    #[test]
    fn null_means_that_the_title_is_not_there() {
        let found = read_match(&film(), Value::Null);

        assert_eq!(found, Ok(None));
    }

    #[test]
    fn a_match_keeps_its_data() {
        let found = read_match(&film(), json!({ "data": { "page": 7 } }));

        assert_eq!(found, Ok(Some(FoundTitle { title: film(), data: json!({ "page": 7 }) })));
    }

    #[test]
    fn a_match_may_have_no_data() {
        let found = read_match(&film(), json!({}));

        assert_eq!(found, Ok(Some(FoundTitle { title: film(), data: Value::Null })));
    }

    #[test]
    fn a_match_that_is_no_object_is_refused() {
        let error = read_match(&film(), json!(true)).unwrap_err();

        assert_eq!(error.to_string(), "the plugin gave a wrong match: it is not an object");
    }
}
