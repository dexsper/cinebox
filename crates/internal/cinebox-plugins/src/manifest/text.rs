//! Texts a plugin shows, in one language or in several.

use serde::{Deserialize, Serialize};

/// Languages of the interface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Language {
    #[default]
    English,
    Russian,
    Ukrainian,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::Russian, Self::Ukrainian];

    /// Key of the language in a plugin's `{ ru, en, uk }` texts and the value of `language` in its code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Russian => "ru",
            Self::Ukrainian => "uk",
        }
    }
}

/// A text of the plugin: the same everywhere, or given per language. At least one language is always there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum Text {
    Same(String),
    #[non_exhaustive]
    Translated {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        en: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ru: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        uk: Option<String>,
    },
}

impl Text {
    /// The text in `language`, or else in English, Russian or Ukrainian, whichever the author wrote.
    #[must_use]
    pub fn get(&self, language: Language) -> &str {
        let [en, ru, uk] = match self {
            Self::Same(text) => return text,
            Self::Translated { en, ru, uk } => [en, ru, uk],
        };

        let asked = match language {
            Language::English => en,
            Language::Russian => ru,
            Language::Ukrainian => uk,
        };

        [asked, en, ru, uk].into_iter().flatten().next().map_or("", String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_language_falls_back() {
        let ru = Some(String::from("Каналы"));
        let uk = Some(String::from("Канали"));
        let text = Text::Translated { en: None, ru, uk };

        assert_eq!(text.get(Language::Ukrainian), "Канали");
        assert_eq!(text.get(Language::English), "Каналы");
    }

    #[test]
    fn json_keeps_both_forms() -> Result<(), serde_json::Error> {
        let same: Text = serde_json::from_str(r#""TV""#)?;
        let translated: Text = serde_json::from_str(r#"{"en":"Channels"}"#)?;

        assert_eq!(same, Text::Same(String::from("TV")));
        assert_eq!(serde_json::to_string(&translated)?, r#"{"en":"Channels"}"#);

        Ok(())
    }
}
