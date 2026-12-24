//! What each title was last watched from.

use std::sync::Arc;

use cinebox_plugins::{Registry, SourceId};
use egui_async::Bind;
use tracing::warn;

use super::jobs::JobError;
use super::save_queue::{Save, SaveQueue};

/// What each title was last watched from: the torrents or a source of a plugin. A choice counts from the moment it is
/// made, also while it is still being written to the disk.
#[derive(Debug, Default)]
pub(crate) struct LastSources {
    unsaved: SaveQueue<Choice>,
}

#[derive(Debug, Clone)]
struct Choice {
    card: String,

    /// `None` for the torrents.
    source: Option<SourceId>,
}

impl Save for Choice {
    type Disk = Registry;

    async fn save(&self, registry: &Registry) {
        let saved = match &self.source {
            Some(source) => registry.set_last_source(&self.card, source).await,
            None => registry.forget_last_source(&self.card).await,
        };

        if let Err(error) = saved {
            warn!(%error, source = ?self.source, "failed to save what a title was last watched from");
        }
    }
}

impl LastSources {
    /// Ends with `None` for the torrents and for a title that nothing was chosen for. `card` is its
    /// [`card_key`](crate::title::card_key).
    pub(crate) fn find(&self, registry: &Arc<Registry>, card: &str) -> Bind<Option<SourceId>, JobError> {
        let mut last_source = Bind::new(true);
        last_source.set_abort(true);

        match self.unsaved.last(|choice| choice.card == card) {
            Some(choice) => last_source.fill(Ok(choice.source)),
            None => last_source.request(read(Arc::clone(registry), card.to_owned())),
        }

        last_source
    }

    /// Does not wait for the disk. `source` is `None` for the torrents.
    pub(crate) fn remember(&self, registry: &Arc<Registry>, card: String, source: Option<SourceId>) {
        self.unsaved.push(registry, Choice { card, source });
    }

    /// Ends once every choice made until then is on the disk or has failed to get there.
    pub(crate) async fn finish(&self) {
        self.unsaved.finish().await;
    }
}

async fn read(registry: Arc<Registry>, card: String) -> Result<Option<SourceId>, JobError> {
    Ok(registry.last_source(&card).await?)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cinebox_plugins::PluginId;

    use super::*;
    use crate::services::db_block_on;
    use crate::services::plugins::tests::TestPlugin;

    const CARD: &str = "movie:603";
    const PATIENCE: Duration = Duration::from_secs(20);

    fn source(name: &str) -> SourceId {
        SourceId { plugin: PluginId::parse("com.example.films").unwrap(), source: name.to_owned() }
    }

    // As if the disk was busy with a choice for another title.
    fn with_busy_disk() -> LastSources {
        let other = Choice { card: String::from("movie:1"), source: None };

        LastSources { unsaved: SaveQueue::stuck_at(other) }
    }

    fn found_at_once(sources: &LastSources, registry: &Arc<Registry>) -> Option<SourceId> {
        let answer = sources.find(registry, CARD).take();

        answer.expect("the answer does not wait for the disk").unwrap()
    }

    #[test]
    fn a_source_counts_before_it_is_saved() {
        let installed = TestPlugin::new("unsaved-source");
        let registry = installed.plugins.registry().unwrap();
        let sources = with_busy_disk();
        sources.remember(registry, CARD.to_owned(), Some(source("hd")));

        let found = found_at_once(&sources, registry);

        assert_eq!(found, Some(source("hd")));
    }

    #[test]
    fn torrents_count_before_the_source_is_forgotten() {
        let installed = TestPlugin::new("unsaved-torrents");
        let registry = installed.plugins.registry().unwrap();
        let sources = with_busy_disk();
        sources.remember(registry, CARD.to_owned(), Some(source("hd")));
        sources.remember(registry, CARD.to_owned(), None);

        let found = found_at_once(&sources, registry);

        assert_eq!(found, None);
    }

    #[test]
    fn the_last_of_many_choices_stays_on_the_disk() {
        let installed = TestPlugin::new("many-choices");
        let registry = installed.plugins.registry().unwrap();
        let sources = LastSources::default();
        for _ in 0..10 {
            sources.remember(registry, CARD.to_owned(), None);
            sources.remember(registry, CARD.to_owned(), Some(source("sd")));
            sources.remember(registry, CARD.to_owned(), Some(source("hd")));
        }

        db_block_on(async { tokio::time::timeout(PATIENCE, sources.finish()).await }).unwrap();

        let on_disk = db_block_on(registry.last_source(CARD)).unwrap();
        assert_eq!(on_disk, Some(source("hd")));
    }
}
