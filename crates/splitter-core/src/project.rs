use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const PROJECT_FORMAT_VERSION: u32 = 1;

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

    /// Excel in these languages opens a CSV file by double-click and reads UTF-8 without a byte
    /// order mark as the old Windows encoding, so the output is written with one.
    pub fn writes_byte_order_mark(&self) -> bool {
        Self::SEMICOLON_LANGUAGES.contains(&self.language())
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValuePrivacy {
    #[default]
    Full,
    Hashed,
    None,
}

impl ValuePrivacy {
    pub fn protect(self, value: &str) -> Option<String> {
        match self {
            Self::Full => Some(value.to_string()),
            Self::Hashed => Some(ContentHash::of(value.as_bytes()).to_string()),
            Self::None => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LogSettings {
    pub enabled: bool,
    pub values: ValuePrivacy,
    pub user: String,
}

impl Default for LogSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            values: ValuePrivacy::default(),
            user: String::new(),
        }
    }
}

impl LogSettings {
    const UNKNOWN_USER: &'static str = "unknown";
    const USER_VARIABLES: [&'static str; 2] = ["USER", "USERNAME"];

    pub fn resolved_user(&self) -> String {
        if !self.user.trim().is_empty() {
            return self.user.clone();
        }
        Self::USER_VARIABLES
            .iter()
            .find_map(|variable| std::env::var(variable).ok())
            .filter(|user| !user.trim().is_empty())
            .unwrap_or_else(|| Self::UNKNOWN_USER.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProposalSettings {
    pub sample_size: usize,
    pub min_coverage: f64,
    pub flag_min: f64,
    pub flag_max: f64,
    pub missing_value: String,
    pub ask_missing_value: bool,
}

impl ProposalSettings {
    const DEFAULT_SAMPLE_SIZE: usize = 20_000;
    const DEFAULT_MIN_COVERAGE: f64 = 0.02;
    const DEFAULT_FLAG_MIN: f64 = 0.02;
    const DEFAULT_FLAG_MAX: f64 = 0.98;
}

impl Default for ProposalSettings {
    fn default() -> Self {
        Self {
            sample_size: Self::DEFAULT_SAMPLE_SIZE,
            min_coverage: Self::DEFAULT_MIN_COVERAGE,
            flag_min: Self::DEFAULT_FLAG_MIN,
            flag_max: Self::DEFAULT_FLAG_MAX,
            missing_value: String::new(),
            ask_missing_value: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ApplySettings {
    pub drift_tolerance: f64,
}

impl ApplySettings {
    const DEFAULT_DRIFT_TOLERANCE: f64 = 0.05;
}

impl Default for ApplySettings {
    fn default() -> Self {
        Self {
            drift_tolerance: Self::DEFAULT_DRIFT_TOLERANCE,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfig {
    pub format_version: u32,
    pub name: String,
    #[serde(default)]
    pub locale: Locale,
    #[serde(default)]
    pub log: LogSettings,
    #[serde(default)]
    pub proposals: ProposalSettings,
    #[serde(default)]
    pub apply: ApplySettings,
}

impl ProjectConfig {
    pub fn named(name: &str) -> Self {
        Self {
            format_version: PROJECT_FORMAT_VERSION,
            name: name.to_string(),
            locale: Locale::default(),
            log: LogSettings::default(),
            proposals: ProposalSettings::default(),
            apply: ApplySettings::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Project {
    root: PathBuf,
    config: ProjectConfig,
}

impl Project {
    pub const CONFIG_FILE: &'static str = "project.toml";
    const CHECKLIST_FILE: &'static str = "checks.toml";
    const RECIPES_DIR: &'static str = "recipes";
    const TESTS_DIR: &'static str = "tests";
    const LOG_DIR: &'static str = "log";
    const OUT_DIR: &'static str = "out";
    const GITIGNORE: &'static str = ".gitignore";
    const GITIGNORE_CONTENT: &'static str = "out/\nexamples/private/\n";
    pub const RECIPE_EXTENSION: &'static str = "toml";
    const FALLBACK_NAME: &'static str = "project";

    pub fn init(directory: &Path) -> Result<Self> {
        let config_path = directory.join(Self::CONFIG_FILE);
        if config_path.exists() {
            return Self::open(directory);
        }
        for subdirectory in [
            Self::RECIPES_DIR,
            Self::TESTS_DIR,
            Self::LOG_DIR,
            Self::OUT_DIR,
        ] {
            let path = directory.join(subdirectory);
            std::fs::create_dir_all(&path).map_err(|error| SplitterError::io(&path, error))?;
        }
        let name = directory
            .canonicalize()
            .ok()
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| Self::FALLBACK_NAME.to_string());
        let config = ProjectConfig::named(&name);
        let text =
            toml_edit::ser::to_string_pretty(&config).expect("project config always serializes");
        write_file(&config_path, &text)?;
        let gitignore = directory.join(Self::GITIGNORE);
        if !gitignore.exists() {
            write_file(&gitignore, Self::GITIGNORE_CONTENT)?;
        }
        Ok(Self {
            root: directory.to_path_buf(),
            config,
        })
    }

    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join(Self::CONFIG_FILE);
        let text =
            std::fs::read_to_string(&path).map_err(|error| SplitterError::io(&path, error))?;
        let config = toml_edit::de::from_str(&text)
            .map_err(|error| SplitterError::syntax(&path, &text, error.span(), error.message()))?;
        Ok(Self {
            root: root.to_path_buf(),
            config,
        })
    }

    pub fn discover(start: &Path) -> Result<Self> {
        let start = start
            .canonicalize()
            .map_err(|error| SplitterError::io(start, error))?;
        start
            .ancestors()
            .find(|directory| directory.join(Self::CONFIG_FILE).is_file())
            .map(Self::open)
            .unwrap_or(Err(SplitterError::ProjectNotFound))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn config(&self) -> &ProjectConfig {
        &self.config
    }

    pub fn recipes_dir(&self) -> PathBuf {
        self.root.join(Self::RECIPES_DIR)
    }

    pub fn recipe_path(&self, name: &str) -> PathBuf {
        self.recipes_dir()
            .join(name)
            .with_extension(Self::RECIPE_EXTENSION)
    }

    pub fn checklist_path(&self) -> PathBuf {
        self.root.join(Self::CHECKLIST_FILE)
    }

    pub fn log_dir(&self) -> PathBuf {
        self.root.join(Self::LOG_DIR)
    }

    pub fn out_dir(&self) -> PathBuf {
        self.root.join(Self::OUT_DIR)
    }
}

fn write_file(path: &Path, content: &str) -> Result<()> {
    crate::replacing_file::ReplacingFile::write_all_to(path, content.as_bytes())
}
