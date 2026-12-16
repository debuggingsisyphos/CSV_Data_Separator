use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const CHECKLIST_FORMAT_VERSION: u32 = 1;

/// What was decided about a column of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum ColumnVerdict {
    Keep {
        /// The common shapes of the column when it was kept, expected in the next files too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        expected: Vec<String>,
    },
    Split {
        recipe: String,
        #[serde(default)]
        done: bool,
    },
}

impl ColumnVerdict {
    pub fn keep() -> Self {
        Self::Keep {
            expected: Vec::new(),
        }
    }

    pub fn keep_expecting(expected: Vec<String>) -> Self {
        Self::Keep { expected }
    }

    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep { .. })
    }

    pub fn is_settled(&self) -> bool {
        match self {
            Self::Keep { .. } => true,
            Self::Split { done, .. } => *done,
        }
    }
}

/// A file the person accepted: its content at the time, and the output written for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcceptedFile {
    pub sha256: ContentHash,
    pub rows: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

impl AcceptedFile {
    pub fn rows_written(&self) -> usize {
        if self.output.is_some() { self.rows } else { 0 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileChecklist {
    #[serde(default)]
    pub columns: BTreeMap<String, ColumnVerdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted: Option<AcceptedFile>,
}

impl FileChecklist {
    pub fn kept_columns(&self) -> usize {
        self.columns
            .values()
            .filter(|verdict| verdict.is_keep())
            .count()
    }

    pub fn split_columns(&self) -> usize {
        self.columns.len() - self.kept_columns()
    }

    /// Whether the verdicts cover exactly these columns, in any order.
    pub fn covers_columns(&self, headers: &[String]) -> bool {
        headers.len() == self.columns.len()
            && headers
                .iter()
                .all(|header| self.columns.contains_key(header))
    }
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
        toml_edit::de::from_str(&text)
            .map_err(|error| SplitterError::syntax(path, &text, error.span(), error.message()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml_edit::ser::to_string_pretty(self).expect("a checklist always serializes");
        std::fs::write(path, text).map_err(|error| SplitterError::io(path, error))
    }

    pub fn file(&self, file: &str) -> Option<&FileChecklist> {
        self.files.get(file)
    }

    pub fn verdict(&self, file: &str, column: &str) -> Option<&ColumnVerdict> {
        self.files.get(file)?.columns.get(column)
    }

    /// Changing a verdict reopens an accepted file.
    pub fn set_verdict(&mut self, file: &str, column: &str, verdict: Option<ColumnVerdict>) {
        let checked = self.files.entry(file.to_string()).or_default();
        checked.accepted = None;
        let columns = &mut checked.columns;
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

    pub fn accept(&mut self, file: &str, accepted: AcceptedFile) {
        self.files.entry(file.to_string()).or_default().accepted = Some(accepted);
    }

    /// The last accepted file, in name order, with exactly these columns: its verdicts can be
    /// taken over by a file of the same shape.
    pub fn accepted_with_columns(&self, headers: &[String]) -> Option<(&str, &FileChecklist)> {
        self.files
            .iter()
            .rev()
            .find(|(_, checked)| checked.accepted.is_some() && checked.covers_columns(headers))
            .map(|(file, checked)| (file.as_str(), checked))
    }
}
