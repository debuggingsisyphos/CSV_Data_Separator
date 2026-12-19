use crate::appearance::Appearance;
use crate::language::{Language, texts};
use anyhow::Context as _;
use serde::{Deserialize, Serialize};
use splitter_core::ReplacingFile;
use std::path::PathBuf;

/// What the person chose in the interface, kept between runs in their settings folder.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    appearance: Option<String>,
}

impl Settings {
    const APP_FOLDER: &'static str = "splitter";
    const FILE_NAME: &'static str = "settings.toml";

    /// Missing or unreadable settings mean the defaults; they never stop the start.
    pub fn load() -> Self {
        Self::path()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| toml_edit::de::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn language(&self) -> Option<Language> {
        self.language.as_deref()?.parse().ok()
    }

    pub fn appearance(&self) -> Option<Appearance> {
        self.appearance.as_deref()?.parse().ok()
    }

    pub fn remember_language(language: Language) -> anyhow::Result<()> {
        Self::remember(|settings| settings.language = Some(language.code().to_string()))
    }

    pub fn remember_appearance(appearance: Appearance) -> anyhow::Result<()> {
        Self::remember(|settings| settings.appearance = Some(appearance.code().to_string()))
    }

    /// Changes one choice in the settings as they are on disk, keeping the others.
    fn remember(change: impl FnOnce(&mut Self)) -> anyhow::Result<()> {
        let mut settings = Self::load();
        change(&mut settings);
        settings.save()
    }

    fn save(&self) -> anyhow::Result<()> {
        let path = Self::path().context(texts().no_settings_folder)?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        ReplacingFile::write_all_to(&path, toml_edit::ser::to_string_pretty(self)?.as_bytes())?;
        Ok(())
    }

    fn path() -> Option<PathBuf> {
        Some(Self::folder()?.join(Self::FILE_NAME))
    }

    /// The folder of splitter's own files: the settings and the last crash report.
    pub fn folder() -> Option<PathBuf> {
        Some(Self::settings_folder()?.join(Self::APP_FOLDER))
    }

    fn settings_folder() -> Option<PathBuf> {
        let variable = |name: &str| std::env::var_os(name).map(PathBuf::from);
        if cfg!(windows) {
            variable("APPDATA")
        } else if cfg!(target_os = "macos") {
            variable("HOME").map(|home| home.join("Library").join("Application Support"))
        } else {
            variable("XDG_CONFIG_HOME")
                .or_else(|| variable("HOME").map(|home| home.join(".config")))
        }
    }
}
