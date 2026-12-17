use crate::csv_source::TextEncoding;
use crate::normalize::NormalizeOp;
use crate::split::FieldStatus;
use serde::{Serialize, Serializer};
use std::fmt;

/// Something a run found that a person should look at. A report lists each with a stable
/// `kind`, its figures and an English `message`; front ends word it in their own language.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Warning {
    /// A step finds its value in clearly fewer rows than when it was made.
    Drift {
        column: String,
        coverage_at_creation: f64,
        coverage: f64,
    },
    /// Rows whose field has a status that needs attention (`ambiguous`, `out_of_range`, …).
    StatusNeedsAttention {
        column: String,
        status: FieldStatus,
        rows: usize,
    },
    DuplicateKeys {
        rows: usize,
    },
    /// The file's delimiter or encoding differs from the recipe's `[input]`.
    DialectMismatch {
        recipe_delimiter: char,
        recipe_encoding: TextEncoding,
        file_delimiter: char,
        file_encoding: TextEncoding,
    },
    /// Rows with more fields than the header; the extra fields are not written.
    ExtraFields {
        rows: usize,
        examples: Vec<String>,
    },
    /// Rows where two columns' steps took some of the same text, so both write it.
    OverlappingClaims {
        first_column: String,
        second_column: String,
        rows: usize,
        examples: Vec<String>,
    },
    /// The recipe was made on cells prepared in ways this reading leaves out.
    MissingPreparation {
        column: String,
        rules: Vec<NormalizeOp>,
    },
    /// A column kept with "expect these shapes" shows other shapes in more than a few rows.
    UnexpectedShapes {
        column: String,
        shapes: Vec<String>,
        rows: usize,
    },
}

impl Warning {
    /// Whether the warning says something about how a recipe splits, so that a column taken
    /// over from another file goes back to a person; a different dialect alone does not.
    pub fn needs_review(&self) -> bool {
        !matches!(self, Self::DialectMismatch { .. })
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Drift {
                column,
                coverage_at_creation,
                coverage,
            } => write!(
                formatter,
                "{column}: coverage dropped from {coverage_at_creation:.3} to {coverage:.3}"
            ),
            Self::StatusNeedsAttention {
                column,
                status,
                rows,
            } => write!(formatter, "{column}: {rows} rows {}", status.label()),
            Self::DuplicateKeys { rows } => {
                write!(formatter, "the key column has {rows} duplicate values")
            }
            Self::DialectMismatch {
                recipe_delimiter,
                recipe_encoding,
                file_delimiter,
                file_encoding,
            } => write!(
                formatter,
                "the input's delimiter or encoding differs from the recipe ('{file_delimiter}' {} instead of '{recipe_delimiter}' {})",
                file_encoding.label(),
                recipe_encoding.label()
            ),
            Self::ExtraFields { rows, examples } => write!(
                formatter,
                "{rows} rows have more fields than the header; the extra fields are not written ({})",
                examples.join(", ")
            ),
            Self::OverlappingClaims {
                first_column,
                second_column,
                rows,
                examples,
            } => write!(
                formatter,
                "{first_column} and {second_column} take the same text in {rows} rows ({})",
                examples.join(", ")
            ),
            Self::MissingPreparation { column, rules } => {
                let rules: Vec<String> = rules.iter().map(ToString::to_string).collect();
                write!(
                    formatter,
                    "{column}: the recipe was made on cells prepared with \"{}\", which this reading leaves out",
                    rules.join("\", \"")
                )
            }
            Self::UnexpectedShapes {
                column,
                shapes,
                rows,
            } => write!(
                formatter,
                "{column} shows shapes it did not show when it was kept, in {rows} rows ({})",
                shapes.join(", ")
            ),
        }
    }
}

/// A warning as a report lists it: its kind and figures, plus the English message.
#[derive(Serialize)]
struct ListedWarning<'a> {
    #[serde(flatten)]
    warning: &'a Warning,
    message: String,
}

pub(crate) fn serialize_listed<S: Serializer>(
    warnings: &[Warning],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(warnings.iter().map(|warning| ListedWarning {
        warning,
        message: warning.to_string(),
    }))
}
