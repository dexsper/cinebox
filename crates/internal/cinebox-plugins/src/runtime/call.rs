//! What the app can ask a plugin to do.

use std::fmt;
use std::time::Duration;

use serde_json::{Map, Value, json};

/// A function of the plugin, by the extension it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Target {
    /// A page of cards of a section.
    Load {
        section: String,
    },

    /// The filters of a section, when the plugin computes them.
    Filters {
        section: String,
    },

    /// Whether a source has a title.
    Match {
        source: String,
    },

    Releases {
        source: String,
    },

    Files {
        source: String,
    },

    /// The address of a file, right before it is played.
    Stream {
        source: String,
    },

    /// Tell a source how far its file was watched.
    Progress {
        source: String,
    },

    Find {
        search: String,
    },

    /// The button of an action setting.
    Action {
        setting: String,
    },
}

/// One call. The plugin gets `subject`, if there is one, and then an object with `options` and a cancellation `signal`.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct Call {
    pub target: Target,
    pub subject: Option<Value>,
    pub options: Map<String, Value>,
    pub timeout: Duration,
}

impl Target {
    /// Names that lead to the function from the object given to `definePlugin`.
    pub(crate) fn path(&self) -> Vec<String> {
        let names: &[&str] = match self {
            Self::Load { section } => &["extensions", "sections", section, "load"],
            Self::Filters { section } => &["extensions", "sections", section, "filters"],
            Self::Match { source } => &["extensions", "sources", source, "match"],
            Self::Releases { source } => &["extensions", "sources", source, "releases"],
            Self::Files { source } => &["extensions", "sources", source, "files"],
            Self::Stream { source } => &["extensions", "sources", source, "stream"],
            Self::Progress { source } => &["extensions", "sources", source, "onProgress"],
            Self::Find { search } => &["extensions", "search", search, "find"],
            Self::Action { setting } => &["settings", setting, "run"],
        };
        names.iter().map(|name| (*name).to_owned()).collect()
    }
}

impl Call {
    const TIMEOUT: Duration = Duration::from_secs(30);

    #[must_use]
    pub fn new(target: Target) -> Self {
        Self { target, subject: None, options: Map::new(), timeout: Self::TIMEOUT }
    }

    #[must_use]
    pub fn subject(self, subject: Value) -> Self {
        Self { subject: Some(subject), ..self }
    }

    #[must_use]
    pub fn option(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.options.insert(name.to_owned(), value.into());

        self
    }

    #[must_use]
    pub fn timeout(self, timeout: Duration) -> Self {
        Self { timeout, ..self }
    }

    pub(crate) fn input(&self) -> String {
        let mut input = json!({ "options": self.options });

        if let Some(subject) = &self.subject {
            input["subject"] = subject.clone();
        }

        input.to_string()
    }
}

impl fmt::Debug for Call {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The rest says what the user watches or looks for, and what a plugin gave may hold a token.
        let mut shown = formatter.debug_struct("Call");
        shown.field("target", &self.target).field("timeout", &self.timeout).finish_non_exhaustive()
    }
}
