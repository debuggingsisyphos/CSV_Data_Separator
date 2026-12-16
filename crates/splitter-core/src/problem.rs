use crate::SplitterError;
use std::error::Error;
use std::fmt;
use std::path::PathBuf;

/// What went wrong, where, and what to do now; the CLI prints it, the GUI shows it as a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub kind: ProblemKind,
    /// The problem in plain words, with its particulars (English; the GUI words it by `kind`).
    pub summary: String,
    pub location: Option<Location>,
    pub fixes: Vec<Fix>,
    /// The underlying reason as the system or a parser gave it, for the details.
    pub cause: Option<String>,
}

impl Problem {
    pub fn new(kind: ProblemKind, summary: impl Into<String>) -> Self {
        Self {
            kind,
            summary: summary.into(),
            location: None,
            fixes: kind.fixes().to_vec(),
            cause: None,
        }
    }

    pub fn at(mut self, location: Location) -> Self {
        self.location = Some(location);
        self
    }

    pub fn because(mut self, cause: impl ToString) -> Self {
        self.cause = Some(cause.to_string());
        self
    }
}

/// A problem with what was being done when it came up, laid out like the Rust compiler's errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemReport {
    pub problem: Problem,
    /// What was being done, outermost first (`while reading januar.csv`).
    pub circumstances: Vec<String>,
}

impl ProblemReport {
    /// Finds the core's error in a chain of errors; the messages wrapped around it are the circumstances.
    pub fn of(error: &(dyn Error + 'static)) -> Option<Self> {
        let mut circumstances = Vec::new();
        let mut current = Some(error);
        while let Some(error) = current {
            if let Some(core_error) = error.downcast_ref::<SplitterError>() {
                return Some(Self {
                    problem: core_error.problem(),
                    circumstances,
                });
            }
            circumstances.push(error.to_string());
            current = error.source();
        }
        None
    }
}

impl fmt::Display for ProblemReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        const THEN: &str = ", then ";
        let problem = &self.problem;
        writeln!(
            formatter,
            "error[{}]: {}",
            problem.kind.name(),
            problem.summary
        )?;
        if let Some(location) = &problem.location {
            writeln!(formatter, "  --> {location}")?;
        }
        for circumstance in &self.circumstances {
            writeln!(formatter, "  = note: {circumstance}")?;
        }
        if let Some(cause) = &problem.cause {
            writeln!(formatter, "  = cause: {cause}")?;
        }
        if !problem.fixes.is_empty() {
            let advice: Vec<&str> = problem.fixes.iter().map(|fix| fix.advice()).collect();
            writeln!(formatter, "  = help: {}", advice.join(THEN))?;
        }
        Ok(())
    }
}

/// Kinds of problems, with stable short names for the docs, the log and searching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProblemKind {
    FileNotFound,
    FileInUse,
    NoPermission,
    FileAccess,
    CsvMalformed,
    FileSyntax,
    NoHeader,
    DuplicateHeader,
    UnknownColumn,
    InvalidRegex,
    InvalidRecipe,
    NewerFormat,
    NoProject,
    NotAllowed,
}

impl ProblemKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::FileNotFound => "file_not_found",
            Self::FileInUse => "file_in_use",
            Self::NoPermission => "no_permission",
            Self::FileAccess => "file_access",
            Self::CsvMalformed => "csv_malformed",
            Self::FileSyntax => "file_syntax",
            Self::NoHeader => "no_header",
            Self::DuplicateHeader => "duplicate_header",
            Self::UnknownColumn => "unknown_column",
            Self::InvalidRegex => "invalid_regex",
            Self::InvalidRecipe => "invalid_recipe",
            Self::NewerFormat => "newer_format",
            Self::NoProject => "no_project",
            Self::NotAllowed => "not_allowed",
        }
    }

    fn fixes(self) -> &'static [Fix] {
        match self {
            Self::FileNotFound => &[Fix::CheckPath],
            Self::FileInUse => &[Fix::CloseOtherProgram, Fix::Retry],
            Self::NoPermission => &[Fix::CheckPermissions],
            Self::FileAccess => &[Fix::CheckPath, Fix::Retry],
            Self::CsvMalformed => &[Fix::CheckCsvLine],
            Self::FileSyntax => &[Fix::CorrectFile],
            Self::NoHeader => &[Fix::AddHeader],
            Self::DuplicateHeader => &[Fix::RenameHeaders],
            Self::UnknownColumn => &[Fix::ChooseColumn],
            Self::InvalidRegex => &[Fix::CorrectRegex],
            Self::InvalidRecipe => &[Fix::CorrectRecipe],
            Self::NewerFormat => &[Fix::UpdateSplitter],
            Self::NoProject => &[Fix::CreateProject],
            Self::NotAllowed => &[],
        }
    }
}

/// Where a problem is: as precise as it is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    File {
        path: PathBuf,
        position: Option<TextPosition>,
    },
    /// A line of the input file.
    InputLine(u64),
    Column(String),
    Pattern(String),
}

impl fmt::Display for Location {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File {
                path,
                position: Some(position),
            } => write!(formatter, "{}:{position}", path.display()),
            Self::File { path, .. } => write!(formatter, "{}", path.display()),
            Self::InputLine(line) => write!(formatter, "line {line} of the input"),
            Self::Column(column) => write!(formatter, "column '{column}'"),
            Self::Pattern(pattern) => write!(formatter, "regex '{pattern}'"),
        }
    }
}

/// A line and column in a text file, both counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextPosition {
    pub line: usize,
    pub column: usize,
}

impl TextPosition {
    pub fn of_byte(text: &str, byte: usize) -> Self {
        let before = &text[..byte.min(text.len())];
        let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);
        Self {
            line: before.matches('\n').count() + 1,
            column: before[line_start..].chars().count() + 1,
        }
    }
}

impl fmt::Display for TextPosition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.line, self.column)
    }
}

/// What a person can do about a problem; the GUI turns some into buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fix {
    CheckPath,
    CloseOtherProgram,
    Retry,
    CheckPermissions,
    CheckCsvLine,
    CorrectFile,
    AddHeader,
    RenameHeaders,
    ChooseColumn,
    CorrectRegex,
    CorrectRecipe,
    UpdateSplitter,
    CreateProject,
}

impl Fix {
    /// The advice in words (English; the GUI words it in its language).
    pub fn advice(self) -> &'static str {
        match self {
            Self::CheckPath => {
                "check that the path is right; the file may have been moved or renamed"
            }
            Self::CloseOtherProgram => "close the file in the other program (often Excel)",
            Self::Retry => "try again",
            Self::CheckPermissions => {
                "check that you may read and write there, or choose another folder"
            }
            Self::CheckCsvLine => "look at that line in a text editor; often a quote is not closed",
            Self::CorrectFile => "correct the file at that position, or restore it from a backup",
            Self::AddHeader => "the first row must name the columns",
            Self::RenameHeaders => "give every column its own name in the first row",
            Self::ChooseColumn => {
                "choose one of the file's columns (`splitter inspect` lists them)"
            }
            Self::CorrectRegex => "correct the regular expression",
            Self::CorrectRecipe => "correct the recipe file",
            Self::UpdateSplitter => "install a newer version of splitter",
            Self::CreateProject => {
                "create a project: `splitter init`, or Create project… in the window"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_lines_and_characters_from_one() {
        let text = "first\nzwölf = 1\n";
        assert_eq!(
            TextPosition::of_byte(text, 0),
            TextPosition { line: 1, column: 1 }
        );
        let equals = text.find('=').unwrap();
        assert_eq!(
            TextPosition::of_byte(text, equals),
            TextPosition { line: 2, column: 7 }
        );
    }
}
