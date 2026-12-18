use crate::csv_source::NotText;
use crate::problem::{Fix, Location, Problem, ProblemKind, TextPosition};
use crate::reading::RowNumber;
use std::io::ErrorKind;
use std::ops::Range;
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
    Parse {
        path: PathBuf,
        reason: String,
        position: Option<TextPosition>,
    },
    #[error("the input has no header row")]
    MissingHeader,
    #[error("{above} like a title above the table; the header looks like row {0}", above = rows_above(*.0))]
    HeaderFurtherDown(RowNumber),
    #[error("the header name '{0}' occurs more than once")]
    DuplicateHeader(String),
    #[error("columns {} have no name but hold values", list_numbers(.0))]
    UnnamedColumns(Vec<usize>),
    #[error("column '{0}' not found in the input")]
    MissingColumn(String),
    #[error("invalid regex '{pattern}': {reason}")]
    InvalidPattern { pattern: String, reason: String },
    #[error("invalid regex in step {step} of {}: {reason}", path.display())]
    InvalidStepPattern {
        path: PathBuf,
        step: String,
        reason: String,
        position: Option<TextPosition>,
    },
    #[error("invalid recipe: {0}")]
    InvalidRecipe(String),
    #[error("recipe format version {found} is newer than the supported version {supported}")]
    UnsupportedFormat { found: u32, supported: u32 },
    #[error("no project found in this directory or above (run `splitter init` first)")]
    ProjectNotFound,
    #[error("{0}")]
    InvalidDecision(String),
    #[error("the output {} is the input file", .0.display())]
    OutputIsInput(PathBuf),
    #[error("{0}")]
    NotText(NotText),
}

impl SplitterError {
    pub fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }

    /// A TOML file that does not parse; `span` is where the parser stopped, in bytes of `text`.
    pub fn syntax(path: &Path, text: &str, span: Option<Range<usize>>, reason: &str) -> Self {
        Self::Parse {
            path: path.to_path_buf(),
            reason: reason.trim().to_string(),
            position: span.map(|span| TextPosition::of_byte(text, span.start)),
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

    /// The error as a person should see it: what, where, and what to do.
    pub fn problem(&self) -> Problem {
        match self {
            Self::Io { path, source } => Self::file_problem(path, source),
            Self::Csv(error) if error.is_io_error() => {
                Problem::new(ProblemKind::FileAccess, "the CSV file cannot be read").because(error)
            }
            Self::Csv(error) => {
                let problem = Problem::new(ProblemKind::CsvMalformed, "the CSV file is malformed");
                match error.position() {
                    Some(position) => problem.at(Location::InputLine(position.line())),
                    None => problem,
                }
                .because(error)
            }
            Self::Parse {
                path,
                reason,
                position,
            } => Problem::new(ProblemKind::FileSyntax, "the file has a syntax error")
                .at(Location::File {
                    path: path.clone(),
                    position: *position,
                })
                .because(reason),
            Self::MissingHeader => Problem::new(ProblemKind::NoHeader, self.to_string()),
            Self::HeaderFurtherDown(header_row) => {
                Problem::new(ProblemKind::TitleAboveHeader, self.to_string())
                    .offering(Fix::ReadFromHeaderRow(*header_row))
            }
            Self::DuplicateHeader(name) => Problem::new(
                ProblemKind::DuplicateHeader,
                "a column name occurs more than once",
            )
            .at(Location::Column(name.clone())),
            Self::UnnamedColumns(numbers) => Problem::new(
                ProblemKind::UnnamedColumns,
                format!(
                    "columns {} have no name but hold values",
                    list_numbers(numbers)
                ),
            ),
            Self::MissingColumn(column) => Problem::new(
                ProblemKind::UnknownColumn,
                format!("the file has no column '{column}'"),
            )
            .at(Location::Column(column.clone())),
            Self::InvalidPattern { pattern, reason } => Problem::new(
                ProblemKind::InvalidRegex,
                "the regular expression is not valid",
            )
            .at(Location::Pattern(pattern.clone()))
            .because(reason),
            Self::InvalidStepPattern {
                path,
                step,
                reason,
                position,
            } => Problem::new(
                ProblemKind::InvalidRegex,
                format!("the regular expression of step {step} is not valid"),
            )
            .at(Location::File {
                path: path.clone(),
                position: *position,
            })
            .because(reason),
            Self::InvalidRecipe(message) => {
                Problem::new(ProblemKind::InvalidRecipe, "the recipe is not valid").because(message)
            }
            Self::UnsupportedFormat { .. } => Problem::new(
                ProblemKind::NewerFormat,
                "the recipe was written by a newer splitter",
            )
            .because(self),
            Self::ProjectNotFound => Problem::new(
                ProblemKind::NoProject,
                "no project found in this folder or above",
            ),
            Self::InvalidDecision(message) => {
                Problem::new(ProblemKind::NotAllowed, "this is not possible here").because(message)
            }
            Self::NotText(NotText::Workbook) => {
                Problem::new(ProblemKind::Workbook, self.to_string())
            }
            Self::NotText(NotText::Binary) => Problem::new(ProblemKind::NotText, self.to_string()),
            Self::OutputIsInput(path) => Problem::new(
                ProblemKind::OutputIsInput,
                "the output would replace the input file",
            )
            .at(Location::File {
                path: path.clone(),
                position: None,
            }),
        }
    }

    fn file_problem(path: &Path, source: &std::io::Error) -> Problem {
        const WINDOWS_SHARING_VIOLATIONS: [i32; 2] = [32, 33];
        let is_in_use = cfg!(windows)
            && source
                .raw_os_error()
                .is_some_and(|code| WINDOWS_SHARING_VIOLATIONS.contains(&code));
        let (kind, summary) = match source.kind() {
            _ if is_in_use => (
                ProblemKind::FileInUse,
                "the file is open in another program",
            ),
            ErrorKind::NotFound => (
                ProblemKind::FileNotFound,
                "the file or folder does not exist",
            ),
            ErrorKind::PermissionDenied => {
                (ProblemKind::NoPermission, "no permission to use the file")
            }
            _ => (
                ProblemKind::FileAccess,
                "the file cannot be read or written",
            ),
        };
        Problem::new(kind, summary)
            .at(Location::File {
                path: path.to_path_buf(),
                position: None,
            })
            .because(source)
    }
}

/// `row 1 looks` or `rows 1–3 look`: the rows above a header row.
fn rows_above(header_row: RowNumber) -> String {
    match header_row.previous() {
        Some(last) if last.is_first() => format!("row {last} looks"),
        Some(last) => format!("rows {}–{last} look", RowNumber::FIRST),
        None => String::new(),
    }
}

/// `2, 3 and 5`.
fn list_numbers(numbers: &[usize]) -> String {
    let texts: Vec<String> = numbers.iter().map(usize::to_string).collect();
    match texts.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => texts.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Recipe;

    #[test]
    fn recipe_syntax_errors_point_at_line_and_column() {
        let path = Path::new("recipes/notebooks.toml");
        let text = "format = 1\nname = \"notebooks\nsteps = []\n";
        let problem = Recipe::from_toml(text, path).unwrap_err().problem();
        assert_eq!(problem.kind, ProblemKind::FileSyntax);
        let Some(Location::File {
            path: located,
            position: Some(position),
        }) = problem.location
        else {
            panic!("no position in {problem:?}");
        };
        assert_eq!(located, path);
        assert_eq!(position.line, 2);
        assert!(problem.cause.is_some());
    }

    #[test]
    fn missing_files_are_told_apart_from_forbidden_ones() {
        let path = Path::new("januar.csv");
        let missing = SplitterError::io(path, std::io::Error::from(ErrorKind::NotFound));
        let forbidden = SplitterError::io(path, std::io::Error::from(ErrorKind::PermissionDenied));
        assert_eq!(missing.problem().kind, ProblemKind::FileNotFound);
        assert_eq!(forbidden.problem().kind, ProblemKind::NoPermission);
        assert!(!missing.problem().fixes.is_empty());
    }

    #[test]
    fn unknown_columns_name_the_column() {
        let problem = SplitterError::MissingColumn("Marke".into()).problem();
        assert_eq!(problem.kind, ProblemKind::UnknownColumn);
        assert_eq!(problem.location, Some(Location::Column("Marke".into())));
    }

    #[cfg(windows)]
    #[test]
    fn files_locked_by_another_program_are_in_use() {
        const SHARING_VIOLATION: i32 = 32;
        let locked = std::io::Error::from_raw_os_error(SHARING_VIOLATION);
        let problem = SplitterError::io(Path::new("out.csv"), locked).problem();
        assert_eq!(problem.kind, ProblemKind::FileInUse);
        assert!(problem.fixes.contains(&crate::Fix::Retry));
    }
}
