//! How a screen notices that something about the plugins is not what it was.

use cinebox_plugins::{Installed, Language, PluginId};

use super::Plugins;

/// The plugins as [`Plugins::refresh_sections`] found them. Another one after every change, of the language too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Moment {
    pub revision: u64,
    pub language: Language,
}

/// Tells when to look at the plugins again, so that nobody does it in every frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Watch {
    /// `None` also while the plugins are not open.
    seen: Option<Moment>,

    has_looked: bool,
}

/// What everything that one plugin said to a screen was made with.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Basis {
    watch: Watch,

    /// `None` before the first look.
    made_with: Option<(Installed, Language)>,
}

impl Watch {
    /// Whether anything may have changed since the last call. `true` the first time.
    #[must_use]
    pub(crate) fn has_news(&mut self, plugins: &Plugins) -> bool {
        let now = Self { seen: plugins.sections.read_at, has_looked: true };

        std::mem::replace(self, now) != now
    }
}

impl Basis {
    /// Whether `plugin` would say something else now than at the last look: it has other settings or other code, the
    /// user has logged in, or the app has another language. `true` the first time. A plugin that is turned off says
    /// nothing, so that is found out once it is on again.
    #[must_use]
    pub(crate) fn has_changed(&mut self, plugins: &Plugins, plugin: &PluginId) -> bool {
        if !self.watch.has_news(plugins) {
            return false;
        }

        let Some((registry, language)) = plugins.registry().zip(plugins.language()) else { return false };

        let Some(plugin) = registry.plugin(plugin).filter(Installed::is_on) else { return false };

        let is_same = self.made_with.as_ref().is_some_and(|(before, told)| {
            // The plugin answers in the language of the app.
            *told == language && plugin.answers_as(before)
        });

        if is_same {
            return false;
        }

        self.made_with = Some((plugin, language));

        true
    }

    /// The plugin at the last look that found something new.
    #[must_use]
    pub(crate) fn plugin(&self) -> Option<&Installed> {
        self.made_with.as_ref().map(|(plugin, _)| plugin)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cinebox_core::{Settings, UiLanguage};

    use super::*;
    use crate::services::db_block_on;
    use crate::services::plugins::tests::TestPlugin;
    use crate::services::plugins::{Change, change};

    /// A plugin and what a screen has from it.
    struct Seen {
        installed: TestPlugin,

        settings: Settings,

        plugin: PluginId,

        basis: Basis,
    }

    impl Seen {
        /// `name` has to differ from the names in the other tests.
        fn new(name: &str) -> Self {
            let plugin = PluginId::parse("com.example.films").unwrap();
            let installed = TestPlugin::new(name);
            let mut seen = Self { installed, settings: Settings::default(), plugin, basis: Basis::default() };

            assert!(seen.has_changed(), "nobody has looked yet");

            seen
        }

        /// As in the next frame of the app.
        fn has_changed(&mut self) -> bool {
            self.installed.plugins.poll(&self.settings);
            let _is_changed = self.installed.plugins.refresh_sections();

            self.basis.has_changed(&self.installed.plugins, &self.plugin)
        }

        fn change(&self, wanted: Change) {
            db_block_on(change(Arc::clone(self.installed.registry()), wanted)).unwrap();
        }
    }

    #[test]
    fn a_plugin_that_is_as_it_was_is_no_news() {
        let mut seen = Seen::new("basis-same");

        assert!(!seen.has_changed());
    }

    #[test]
    fn another_language_is_news_once() {
        let mut seen = Seen::new("basis-language");
        seen.settings.general.language = UiLanguage::Russian;

        assert!(seen.has_changed());
        assert!(!seen.has_changed());
    }

    #[test]
    fn a_plugin_turned_off_and_on_is_no_news() {
        let mut seen = Seen::new("basis-off");

        seen.change(Change::TurnOff(seen.plugin.clone()));
        assert!(!seen.has_changed());

        seen.change(Change::TurnOn(seen.plugin.clone()));
        assert!(!seen.has_changed());
    }

    #[test]
    fn what_changed_while_the_plugin_was_off_is_news_once_it_is_on() {
        let mut seen = Seen::new("basis-changed-off");
        seen.change(Change::TurnOff(seen.plugin.clone()));
        seen.settings.general.language = UiLanguage::Russian;
        assert!(!seen.has_changed());

        seen.change(Change::TurnOn(seen.plugin.clone()));

        assert!(seen.has_changed());
    }
}
