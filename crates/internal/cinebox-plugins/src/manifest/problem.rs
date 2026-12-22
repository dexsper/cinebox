//! What can be wrong with a manifest and how it is told to the author.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::compile::Location;

const MAX_SHOWN_NAME_BYTES: usize = 200;

/// Something wrong with one field of the manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Problem {
    /// Names from the outermost object to the field; elements of a list go by number.
    pub path: Vec<String>,

    pub kind: ProblemKind,

    /// Where the field is written, when it is written in the main file.
    pub at: Option<Location>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ProblemKind {
    Unknown {
        suggestion: Option<String>,
    },

    Missing,

    Wrong {
        expected: String,
    },

    /// The type is right, the value is not.
    Invalid {
        reason: String,
    },

    NeedsApi(u32),

    Deprecated {
        replaced_by: String,
    },

    /// This version of Cinebox reads the field and does nothing with it.
    Unsupported,
}

impl Problem {
    /// Cuts the names in the path down to a length that is fit to be shown and stored.
    pub(crate) fn shortened(mut self) -> Self {
        for name in self.path.iter_mut().filter(|name| name.len() > MAX_SHOWN_NAME_BYTES) {
            name.truncate(name.floor_char_boundary(MAX_SHOWN_NAME_BYTES));
            name.push_str("...");
        }

        self
    }
}

impl ProblemKind {
    pub(super) fn wrong(expected: &str) -> Self {
        Self::Wrong { expected: expected.to_owned() }
    }

    /// Whether the plugin cannot be installed until this is fixed. A field nothing like the known ones may come from a
    /// newer Cinebox, so it is only pointed out.
    #[must_use]
    pub const fn is_fatal(&self) -> bool {
        !matches!(self, Self::Unknown { suggestion: None } | Self::Deprecated { .. } | Self::Unsupported)
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(at) = &self.at {
            write!(formatter, "{at}: ")?;
        }

        let path = self.path.join(".");

        match &self.kind {
            ProblemKind::Unknown { suggestion: Some(name) } => {
                write!(formatter, "unknown field `{path}`, did you mean `{name}`?")
            }
            ProblemKind::Unknown { suggestion: None } => write!(formatter, "unknown field `{path}`"),
            ProblemKind::Missing => write!(formatter, "`{path}` is missing"),
            ProblemKind::Wrong { expected } => write!(formatter, "`{path}` must be {expected}"),
            ProblemKind::Invalid { reason } => write!(formatter, "`{path}`: {reason}"),
            ProblemKind::NeedsApi(api) => write!(formatter, "`{path}` needs api {api}"),
            ProblemKind::Deprecated { replaced_by } => {
                write!(formatter, "`{path}` is deprecated, use `{replaced_by}`")
            }
            ProblemKind::Unsupported => write!(formatter, "`{path}` is not supported yet"),
        }
    }
}

pub(super) fn join(problems: &[Problem]) -> String {
    let lines: Vec<String> = problems.iter().map(Problem::to_string).collect();

    lines.join("; ")
}
