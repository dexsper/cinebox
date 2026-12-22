//! The names an object of the manifest may have.

use super::suggestion::closest;
use crate::manifest::ProblemKind;

#[derive(Debug, Clone, Copy)]
pub(super) struct Field {
    pub(super) name: &'static str,

    /// The name to use now, for one that only old plugins should have.
    replaced_by: Option<&'static str>,

    is_supported: bool,
}

impl Field {
    pub(super) const fn new(name: &'static str) -> Self {
        Self { name, replaced_by: None, is_supported: true }
    }

    /// A field of a later stage: it is accepted, and the author is told that nothing happens yet.
    pub(super) const fn planned(name: &'static str) -> Self {
        Self { name, replaced_by: None, is_supported: false }
    }
}

/// `None` when nothing is wrong with having a field called `name` where the `known` ones are expected.
pub(super) fn complaint(name: &str, known: &[Field]) -> Option<ProblemKind> {
    let Some(field) = known.iter().find(|field| field.name == name) else {
        return Some(ProblemKind::Unknown { suggestion: closest(name, known).map(str::to_owned) });
    };

    if let Some(replaced_by) = field.replaced_by {
        return Some(ProblemKind::Deprecated { replaced_by: replaced_by.to_owned() });
    }

    (!field.is_supported).then_some(ProblemKind::Unsupported)
}
