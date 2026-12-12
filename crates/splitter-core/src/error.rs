use std::path::{Path, PathBuf};

pub type Result<T> = std::result::Result<T, SplitterError>;

#[derive(Debug, thiserror::Error)]
pub enum SplitterError {
    #[error("cannot access {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("CSV error: {0}")]
    Csv(#[from] csv::Error),
    #[error("cannot parse {path}: {reason}")]
    Parse { path: PathBuf, reason: String },
    #[error("the input has no header row")]
    MissingHeader,
    #[error("the header name '{0}' occurs more than once")]
    DuplicateHeader(String),
    #[error("column '{0}' not found in the input")]
    MissingColumn(String),
    #[error("invalid regex '{pattern}': {reason}")]
    InvalidPattern { pattern: String, reason: String },
    #[error("invalid recipe: {0}")]
    InvalidRecipe(String),
    #[error("recipe format version {found} is newer than the supported version {supported}")]
    UnsupportedFormat { found: u32, supported: u32 },
    #[error("no project found in this directory or above (run `splitter init` first)")]
    ProjectNotFound,
    #[error("{0}")]
    InvalidDecision(String),
}

impl SplitterError {
    pub fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }

    pub fn parse(path: &Path, reason: impl ToString) -> Self {
        Self::Parse {
            path: path.to_path_buf(),
            reason: reason.to_string(),
        }
    }

    pub fn decision(message: impl Into<String>) -> Self {
        Self::InvalidDecision(message.into())
    }

    pub fn invalid_pattern(pattern: &str, reason: impl ToString) -> Self {
        Self::InvalidPattern {
            pattern: pattern.to_string(),
            reason: reason.to_string(),
        }
    }
}
