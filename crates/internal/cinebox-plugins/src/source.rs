//! What the app and a source tell each other. Answers are checked here once and trusted after.

mod release;
mod stream;
mod title;

use std::collections::HashSet;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::runtime::CallError;

pub use release::{Release, SourceFile};
pub(crate) use release::{read_files, read_releases};
pub(crate) use stream::read_stream;
pub use stream::{Progress, ProgressEvent, Quality, Stream, StreamKind, StreamReason, Subtitle};
pub(crate) use title::read_match;
pub use title::{FoundTitle, Season, Title};

/// What is wrong with an answer. It names the field and never shows the value, which may hold a token.
#[derive(Debug, thiserror::Error)]
enum Mistake {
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

    #[error("entry {index}: {mistake}")]
    InEntry { index: usize, mistake: Box<Self> },

    #[error("`{field}`: {mistake}")]
    InField { field: &'static str, mistake: Box<Self> },
}

/// One field of an answer. A wrong value waits here until the field is asked for by its name.
#[derive(Debug, Default)]
enum Field<T> {
    #[default]
    Missing,
    Wrong,
    Given(T),
}

impl Mistake {
    fn in_entry(self, index: usize) -> Self {
        Self::InEntry { index, mistake: Box::new(self) }
    }

    fn in_field(self, field: &'static str) -> Self {
        Self::InField { field, mistake: Box::new(self) }
    }

    fn into_error(self, what: &'static str) -> CallError {
        CallError::WrongAnswer { what, reason: self.to_string() }
    }
}

impl<T> Field<T> {
    fn optional(self, name: &'static str) -> Result<Option<T>, Mistake> {
        match self {
            Self::Missing => Ok(None),
            Self::Wrong => Err(Mistake::Wrong(name)),
            Self::Given(value) => Ok(Some(value)),
        }
    }

    fn required(self, name: &'static str) -> Result<T, Mistake> {
        self.optional(name)?.ok_or(Mistake::Missing(name))
    }
}

impl Field<String> {
    fn id(self) -> Result<String, Mistake> {
        let id = self.required("id")?;
        if id.trim().is_empty() {
            return Err(Mistake::EmptyId);
        }

        Ok(id)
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

/// `T` has only fields that take any value, so nothing but the kind of `answer` can be wrong.
fn read_object<T: DeserializeOwned>(answer: &Value) -> Result<T, Mistake> {
    // From a list serde would take the items for the fields in their order.
    if !answer.is_object() {
        return Err(Mistake::NotAnObject);
    }

    T::deserialize(answer).map_err(|_| Mistake::NotAnObject)
}

fn read_list<T>(answer: Value, limit: usize, read: impl Fn(Value) -> Result<T, Mistake>) -> Result<Vec<T>, Mistake> {
    let Value::Array(entries) = answer else { return Err(Mistake::NotAList) };

    if entries.len() > limit {
        return Err(Mistake::TooMany(limit));
    }

    let entries = entries.into_iter().enumerate();
    entries.map(|(index, entry)| read(entry).map_err(|mistake| mistake.in_entry(index))).collect()
}

fn refuse_repeated<'ids>(ids: impl Iterator<Item = &'ids str>) -> Result<(), Mistake> {
    let mut known = HashSet::new();

    for (index, id) in ids.enumerate() {
        if !known.insert(id) {
            return Err(Mistake::RepeatedId.in_entry(index));
        }
    }

    Ok(())
}
