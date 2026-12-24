//! The question to one source whether it has the title.

use std::sync::Arc;

use cinebox_plugins::{FoundTitle, Registry, SourceId, Title};
use egui_async::Bind;
use tracing::warn;

use crate::i18n::errors::UserError;
use crate::services::jobs::{self, JobError};
use crate::services::plugins::{Basis, Plugins, SourceEntry};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum CheckStatus {
    Checking,
    Found(FoundTitle),
    Missing,
    Failed(UserError),
}

impl CheckStatus {
    #[must_use]
    pub(super) fn failure(&self) -> Option<&UserError> {
        match self {
            Self::Failed(error) => Some(error),
            Self::Checking | Self::Found(_) | Self::Missing => None,
        }
    }
}

#[derive(Debug)]
pub(super) struct SourceCheck {
    pub entry: SourceEntry,
    pub status: CheckStatus,
    /// What `status` was made with.
    pub basis: Basis,
    search: Bind<Option<FoundTitle>, JobError>,
}

impl SourceCheck {
    /// The source is asked with the first [`Self::follow`].
    #[must_use]
    pub(super) fn new(entry: SourceEntry) -> Self {
        let mut search = Bind::new(true);
        search.set_abort(true);

        Self { entry, status: CheckStatus::Checking, basis: Basis::default(), search }
    }

    /// Asks the source if it would say something else now. `false` when the user does not have it any more.
    #[must_use]
    pub(super) fn follow(&mut self, plugins: &Plugins, title: &Title) -> bool {
        let found = plugins.registry().zip(plugins.source(&self.entry.id));

        let Some((registry, entry)) = found else {
            self.abort();
            return false;
        };

        // Its texts may be those of other code or in another language.
        self.entry = entry;

        if self.basis.has_changed(plugins, &self.entry.id.plugin) {
            self.ask(Arc::clone(registry), title.clone());
        }

        true
    }

    pub(super) fn ask(&mut self, registry: Arc<Registry>, title: Title) {
        self.status = CheckStatus::Checking;
        self.search.request(jobs::find_in_source(registry, self.entry.id.clone(), title));
    }

    /// Whether the source failed in a way that only another try can fix.
    #[must_use]
    pub(super) fn can_retry(&self) -> bool {
        matches!(&self.status, CheckStatus::Failed(error) if error.fix.is_none())
    }

    pub(super) fn poll(&mut self) {
        let Some(answer) = self.search.take() else { return };

        self.status = match answer {
            Ok(Some(found)) => CheckStatus::Found(found),
            Ok(None) => CheckStatus::Missing,
            Err(error) => {
                let SourceId { plugin, source } = &self.entry.id;
                warn!(%plugin, %source, %error, "cannot look for a title in the source");
                CheckStatus::Failed(UserError::from(&error))
            }
        };
    }

    pub(super) fn abort(&mut self) {
        self.search.abort();
    }
}

#[cfg(test)]
pub(super) fn test_found() -> FoundTitle {
    let title = Title {
        id: None,
        tmdb_id: Some(603),
        imdb_id: None,
        title: String::from("The Matrix"),
        original_title: None,
        year: Some(1999),
        seasons: None,
    };

    FoundTitle { title, data: serde_json::Value::Null }
}

/// A check of the source `source` that asks nobody.
#[cfg(test)]
pub(super) fn test_check(source: &str, status: CheckStatus) -> SourceCheck {
    let plugin = cinebox_plugins::PluginId::parse("com.example.films").unwrap();
    let id = SourceId { plugin, source: source.to_owned() };
    let entry = SourceEntry { id, title: source.to_owned(), plugin_name: String::from("Films") };

    SourceCheck { entry, status, basis: Basis::default(), search: Bind::new(true) }
}

#[cfg(test)]
mod tests {
    use cinebox_plugins::CallError;

    use super::*;

    #[test]
    fn an_answer_with_the_title_is_found() {
        let mut check = test_check("hd", CheckStatus::Checking);
        check.search.fill(Ok(Some(test_found())));

        check.poll();

        assert_eq!(check.status, CheckStatus::Found(test_found()));
    }

    #[test]
    fn an_answer_without_the_title_is_missing() {
        let mut check = test_check("hd", CheckStatus::Checking);
        check.search.fill(Ok(None));

        check.poll();

        assert_eq!(check.status, CheckStatus::Missing);
    }

    #[test]
    fn a_plugin_turned_off_fails_with_its_own_error() {
        let error = JobError::from(CallError::Unavailable);
        let expected = UserError::from(&error);
        let mut check = test_check("hd", CheckStatus::Checking);
        check.search.fill(Err(error));

        check.poll();

        assert_eq!(check.status, CheckStatus::Failed(expected));
    }

    #[test]
    fn a_source_without_an_answer_is_still_checking() {
        let mut check = test_check("hd", CheckStatus::Checking);

        check.poll();

        assert_eq!(check.status, CheckStatus::Checking);
    }
}
