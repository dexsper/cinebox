//! What a plugin says about itself, checked once and then trusted.

mod hosts;
mod problem;
pub(crate) mod schema;
pub(crate) mod source;
mod text;
pub(crate) mod tree;

use std::fmt;

use semver::Version;
use serde::{Deserialize, Serialize};

use crate::compile::Location;
pub use hosts::{HostPattern, HostPatternError};
pub use problem::{Problem, ProblemKind};
pub use text::{Language, Text};

/// Newest plugin API this build runs.
pub(crate) const API_VERSION: u32 = 1;

/// Reverse-domain id such as `com.example.tv`: lower-case letters, digits and `-` in at least two dotted parts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PluginId(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a plugin id")]
pub struct InvalidPluginId(String);

/// A checked manifest. It is stored with the plugin, so menus are built without running it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Manifest {
    pub id: PluginId,

    pub name: Text,

    pub version: Version,

    pub hosts: Vec<HostPattern>,

    pub settings: Vec<Setting>,

    pub sections: Vec<Section>,

    pub sources: Vec<Source>,

    pub search: Vec<SearchTab>,

    /// What the author should look at, though the plugin works.
    #[serde(default)]
    pub warnings: Vec<Problem>,
}

/// One value the user fills in on the plugin's page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Setting {
    pub key: String,
    pub title: Text,
    pub kind: SettingKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SettingKind {
    Text,

    /// Hidden on screen and cut out of the plugin's logs.
    Secret,

    /// An address the plugin may reach even on the local network.
    Url,

    Toggle,

    Select(Vec<Choice>),

    /// A button that runs a function of the plugin.
    Action,
}

/// One option of a select setting or of a section filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Choice {
    pub id: String,
    pub title: Text,
}

/// A menu entry that opens a grid or shelves of cards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Section {
    pub id: String,

    pub title: Text,

    /// Name of a Material icon.
    pub icon: Option<String>,

    pub filters: Filters,

    pub has_screen: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Filters {
    #[default]
    None,

    Fixed(Vec<Filter>),

    /// The plugin computes them, for example from the genres its server knows.
    Computed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Filter {
    pub id: String,
    pub title: Text,
    pub options: Vec<Choice>,
}

/// Something to play a title from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Source {
    pub id: String,
    pub title: Text,
    pub has_releases: bool,
    pub has_screen: bool,
    pub has_progress: bool,
}

/// A tab on the search screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SearchTab {
    pub id: String,
    pub title: Text,
}

/// Why a plugin's manifest is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ManifestError {
    #[error("the plugin needs a newer Cinebox (plugin api {0})")]
    NewerApi(u32),

    #[error("{file} must call definePlugin with an object")]
    NoDefinition { file: String },

    /// `id` and `api` are read without running the code, so they cannot be computed.
    #[error("{at}: `{field}` must be written as a plain value")]
    NotLiteral { at: Location, field: &'static str },

    #[error("the manifest is larger than allowed")]
    TooBig,

    #[error("the manifest has mistakes: {}", problem::join(.0))]
    Problems(Vec<Problem>),
}

impl PluginId {
    const MAX_LEN: usize = 64;

    /// `None` unless `id` has the documented form. The id names a folder, so what Windows reserves is refused too.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        // Windows reserves a name by its part before the first dot: `con.example` opens the console too.
        let (first, _) = id.split_once('.')?;
        let is_valid = id.len() <= Self::MAX_LEN && id.split('.').all(is_label) && !is_reserved_on_windows(first);

        is_valid.then(|| Self(id.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for PluginId {
    type Error = InvalidPluginId;

    fn try_from(id: String) -> Result<Self, Self::Error> {
        Self::parse(&id).ok_or(InvalidPluginId(id))
    }
}

impl From<PluginId> for String {
    fn from(id: PluginId) -> Self {
        id.0
    }
}

fn is_label(label: &str) -> bool {
    let is_label_char = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    let is_trimmed = !label.starts_with('-') && !label.ends_with('-');

    !label.is_empty() && is_trimmed && label.bytes().all(is_label_char)
}

fn is_reserved_on_windows(name: &str) -> bool {
    if matches!(name, "con" | "prn" | "aux" | "nul") {
        return true;
    }

    let port = name.strip_prefix("com").or_else(|| name.strip_prefix("lpt"));

    port.is_some_and(|port| port.len() == 1 && port.bytes().all(|byte| byte.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_ids_are_reverse_domains() {
        for id in ["com.example.tv", "io.github.some-one.tv2", "a.b"] {
            assert!(PluginId::parse(id).is_some(), "{id}");
        }

        for id in ["", "tv", "Com.example", "com..tv", ".com.tv", "com.tv.", "com.-tv", "com.a/b", "../a.b", "com.т"] {
            assert!(PluginId::parse(id).is_none(), "{id}");
        }
    }

    #[test]
    fn names_windows_reserves_are_refused() {
        for id in ["con.example", "nul.tv", "com1.example", "lpt9.tv"] {
            assert!(PluginId::parse(id).is_none(), "{id}");
        }
    }
}
