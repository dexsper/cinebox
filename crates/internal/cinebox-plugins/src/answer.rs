//! How answers of plugins are read: field by field, with one message for whatever is wrong first.

use std::collections::HashSet;
use std::hash::Hash;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use url::Url;

use crate::manifest::Problem;
use crate::runtime::CallError;

/// What is wrong with an answer. It names the field and never shows the value, which may hold a token.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Mistake {
    #[error("it is not an object")]
    NotAnObject,

    #[error("it is not a list")]
    NotAList,

    #[error("it has more than {0} entries")]
    TooMany(usize),

    #[error("`{0}` is missing")]
    Missing(&'static str),

    #[error("`{0}` has a wrong value")]
    Wrong(&'static str),

    #[error("`{field}` is longer than {limit} characters")]
    TooLong { field: &'static str, limit: usize },

    #[error("`id` is empty")]
    EmptyId,

    #[error("another entry has the same `id`")]
    RepeatedId,

    #[error("`{0}` is not an http or https address")]
    NotAnAddress(&'static str),

    #[error("`{0}` leads to an address the plugin may not use")]
    OutOfReach(&'static str),

    #[error("`headers` has a name or a value that cannot be sent")]
    BadHeader,

    #[error("`live` cannot go with a separate `audio`")]
    LiveWithAudio,

    #[error("`items` cannot go with `shelves`")]
    ItemsWithShelves,

    #[error("`shelves` have no more pages, so `hasMore` cannot be true")]
    MoreShelves,

    #[error("`source` is not one of the plugin's sources")]
    UnknownSource,

    #[error("{0}")]
    InFilters(Box<Problem>),

    #[error("entry {index}: {mistake}")]
    InEntry { index: usize, mistake: Box<Self> },

    #[error("`{field}`: {mistake}")]
    InField { field: &'static str, mistake: Box<Self> },
}

/// One field of an answer. A wrong value waits here until the field is asked for by its name.
#[derive(Debug, Default)]
pub(crate) enum Field<T> {
    #[default]
    Missing,
    Wrong,
    Given(T),
}

impl Mistake {
    pub(crate) fn in_entry(self, index: usize) -> Self {
        Self::InEntry { index, mistake: Box::new(self) }
    }

    pub(crate) fn in_field(self, field: &'static str) -> Self {
        Self::InField { field, mistake: Box::new(self) }
    }

    pub(crate) fn into_error(self, what: &'static str) -> CallError {
        CallError::WrongAnswer { what, reason: self.to_string() }
    }
}

impl<T> Field<T> {
    pub(crate) fn optional(self, name: &'static str) -> Result<Option<T>, Mistake> {
        match self {
            Self::Missing => Ok(None),
            Self::Wrong => Err(Mistake::Wrong(name)),
            Self::Given(value) => Ok(Some(value)),
        }
    }

    pub(crate) fn required(self, name: &'static str) -> Result<T, Mistake> {
        self.optional(name)?.ok_or(Mistake::Missing(name))
    }
}

impl Field<String> {
    pub(crate) fn id(self) -> Result<String, Mistake> {
        let id = self.required("id")?;
        if id.trim().is_empty() {
            return Err(Mistake::EmptyId);
        }

        Ok(id)
    }

    /// An id of at most `limit` characters.
    pub(crate) fn short_id(self, limit: usize) -> Result<String, Mistake> {
        let id = self.id()?;
        refuse_long("id", &id, limit)?;

        Ok(id)
    }

    /// A text of at most `limit` characters. `None` also for a blank one: many sites say so that they have nothing.
    pub(crate) fn text(self, name: &'static str, limit: usize) -> Result<Option<String>, Mistake> {
        let Some(text) = self.optional(name)?.filter(|text| !text.trim().is_empty()) else { return Ok(None) };

        refuse_long(name, &text, limit)?;

        Ok(Some(text))
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Field<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if value.is_null() {
            return Ok(Self::Missing);
        }

        Ok(serde_json::from_value(value).map_or(Self::Wrong, Self::Given))
    }
}

fn refuse_long(field: &'static str, text: &str, limit: usize) -> Result<(), Mistake> {
    if text.chars().count() > limit {
        return Err(Mistake::TooLong { field, limit });
    }

    Ok(())
}

/// Moves a list or an object out of `answer`, so that nothing in it is copied. `None` for null too.
///
/// The rest is for [`read_object`], which also tells when `answer` has no fields at all.
pub(crate) fn take(answer: &mut Value, name: &str) -> Option<Value> {
    let value = answer.get_mut(name)?.take();

    (!value.is_null()).then_some(value)
}

/// `T` has only fields that take any value, so nothing but the kind of `answer` can be wrong. It copies what it reads:
/// lists and objects go through [`take`] first.
pub(crate) fn read_object<T: DeserializeOwned>(answer: &Value) -> Result<T, Mistake> {
    // From a list serde would take the items for the fields in their order.
    if !answer.is_object() {
        return Err(Mistake::NotAnObject);
    }

    T::deserialize(answer).map_err(|_| Mistake::NotAnObject)
}

pub(crate) fn read_list<T>(
    answer: Value,
    limit: usize,
    read: impl Fn(Value) -> Result<T, Mistake>,
) -> Result<Vec<T>, Mistake> {
    let Value::Array(entries) = answer else { return Err(Mistake::NotAList) };

    if entries.len() > limit {
        return Err(Mistake::TooMany(limit));
    }

    let entries = entries.into_iter().enumerate();
    entries.map(|(index, entry)| read(entry).map_err(|mistake| mistake.in_entry(index))).collect()
}

pub(crate) fn refuse_repeated<T: Eq + Hash>(ids: impl Iterator<Item = T>) -> Result<(), Mistake> {
    let mut known = HashSet::new();

    for (index, id) in ids.enumerate() {
        if !known.insert(id) {
            return Err(Mistake::RepeatedId.in_entry(index));
        }
    }

    Ok(())
}

/// Whether the plugin may use the address is another question.
pub(crate) fn read_address(name: &'static str, text: &str) -> Result<Url, Mistake> {
    let url = Url::parse(text).map_err(|_| Mistake::NotAnAddress(name))?;

    if !matches!(url.scheme(), "http" | "https") {
        return Err(Mistake::NotAnAddress(name));
    }

    Ok(url)
}
