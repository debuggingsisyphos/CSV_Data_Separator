use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Locale(String);

impl Locale {
    const DEFAULT_TAG: &'static str = "de-DE";
    const SEMICOLON_LANGUAGES: [&'static str; 6] = ["de", "fr", "it", "es", "nl", "pl"];

    pub fn new(tag: impl Into<String>) -> Self {
        Self(tag.into())
    }

    pub fn tag(&self) -> &str {
        &self.0
    }

    pub fn language(&self) -> &str {
        self.0.split(['-', '_']).next().unwrap_or_default()
    }

    pub fn preferred_delimiter(&self) -> u8 {
        if Self::SEMICOLON_LANGUAGES.contains(&self.language()) {
            b';'
        } else {
            b','
        }
    }
}

impl Default for Locale {
    fn default() -> Self {
        Self::new(Self::DEFAULT_TAG)
    }
}
