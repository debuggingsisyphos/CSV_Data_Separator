use crate::error::{Result, SplitterError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const CHECKLIST_FORMAT_VERSION: u32 = 1;

/// What was decided about a column of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum ColumnVerdict {
    Keep,
    Split {
        recipe: String,
        #[serde(default)]
        done: bool,
    },
}

impl ColumnVerdict {
    pub fn is_settled(&self) -> bool {
        match self {
            Self::Keep => true,
            Self::Split { done, .. } => *done,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileChecklist {
    #[serde(default)]
    pub columns: BTreeMap<String, ColumnVerdict>,
}

/// The verdicts for the columns of every file in a project, kept in a human-readable file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checklist {
    pub format_version: u32,
    #[serde(default)]
    pub files: BTreeMap<String, FileChecklist>,
}

impl Default for Checklist {
    fn default() -> Self {
        Self {
            format_version: CHECKLIST_FORMAT_VERSION,
            files: BTreeMap::new(),
        }
    }
}

impl Checklist {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path).map_err(|error| SplitterError::io(path, error))?;
        toml_edit::de::from_str(&text).map_err(|error| SplitterError::parse(path, error))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml_edit::ser::to_string_pretty(self).expect("a checklist always serializes");
        std::fs::write(path, text).map_err(|error| SplitterError::io(path, error))
    }

    pub fn verdict(&self, file: &str, column: &str) -> Option<&ColumnVerdict> {
        self.files.get(file)?.columns.get(column)
    }

    pub fn set_verdict(&mut self, file: &str, column: &str, verdict: Option<ColumnVerdict>) {
        let columns = &mut self.files.entry(file.to_string()).or_default().columns;
        match verdict {
            Some(verdict) => {
                columns.insert(column.to_string(), verdict);
            }
            None => {
                columns.remove(column);
            }
        }
        if columns.is_empty() {
            self.files.remove(file);
        }
    }
}
