use crate::csv_source::CsvSource;
use crate::error::{Result, SplitterError};
use crate::recipe::Recipe;
use crate::split::{CompiledRecipe, SplitRow};
use serde::Serialize;

const FIRST_DATA_LINE: usize = 2;

#[derive(Debug, Clone, PartialEq)]
pub struct GoldRow {
    pub line: usize,
    pub original: String,
    pub expected: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoldStandard {
    file_name: String,
    columns: Vec<String>,
    rows: Vec<GoldRow>,
}

impl GoldStandard {
    pub fn read(source: &CsvSource, recipe: &Recipe) -> Result<Self> {
        let source_column = &recipe.input.column;
        let source_index = source.column_index(source_column)?;
        let columns: Vec<String> = source
            .headers()
            .iter()
            .filter(|header| *header != source_column)
            .cloned()
            .collect();
        if columns.is_empty() {
            return Err(SplitterError::InvalidRecipe(format!(
                "the gold file {} has no expected columns besides '{source_column}'",
                source.file_name()
            )));
        }
        let indices: Vec<usize> = columns
            .iter()
            .map(|column| source.column_index(column))
            .collect::<Result<_>>()?;
        let rows = source
            .records()
            .enumerate()
            .map(|(index, record)| {
                let record = record?;
                Ok(GoldRow {
                    line: index + FIRST_DATA_LINE,
                    original: record[source_index].clone(),
                    expected: indices.iter().map(|index| record[*index].clone()).collect(),
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            file_name: source.file_name().to_string(),
            columns,
            rows,
        })
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn rows(&self) -> &[GoldRow] {
        &self.rows
    }

    pub fn evaluate(&self, recipe: &Recipe, compiled: &CompiledRecipe) -> EvaluationReport {
        let produced: Vec<Option<ProducedColumn>> = self
            .columns
            .iter()
            .map(|column| ProducedColumn::locate(column, recipe, compiled))
            .collect();
        let mut correct_per_column = vec![0; self.columns.len()];
        let mut correct_rows = 0;
        let mut mismatches = Vec::new();
        for row in &self.rows {
            let split = compiled.split(&row.original);
            let mut row_is_correct = true;
            for (index, expected) in row.expected.iter().enumerate() {
                let actual = produced[index]
                    .as_ref()
                    .map_or("", |column| column.value_in(&split));
                if actual.trim() == expected.trim() {
                    correct_per_column[index] += 1;
                    continue;
                }
                row_is_correct = false;
                mismatches.push(Mismatch {
                    line: row.line,
                    column: self.columns[index].clone(),
                    original: row.original.clone(),
                    expected: expected.clone(),
                    actual: actual.to_string(),
                });
            }
            if row_is_correct {
                correct_rows += 1;
            }
        }
        let columns = self
            .columns
            .iter()
            .zip(&produced)
            .zip(correct_per_column)
            .map(|((column, produced), correct)| ColumnAccuracy {
                column: column.clone(),
                produced: produced.is_some(),
                correct,
                accuracy: crate::share(correct, self.rows.len()),
            })
            .collect();
        EvaluationReport {
            recipe: recipe.name.clone(),
            gold_file: self.file_name.clone(),
            rows: self.rows.len(),
            row_accuracy: crate::share(correct_rows, self.rows.len()),
            columns,
            mismatches,
        }
    }
}

enum ProducedColumn {
    Field(usize),
    Residual,
}

impl ProducedColumn {
    fn locate(column: &str, recipe: &Recipe, compiled: &CompiledRecipe) -> Option<Self> {
        if column == recipe.output.residual_column {
            return Some(Self::Residual);
        }
        compiled
            .output_columns()
            .iter()
            .position(|name| *name == column)
            .map(Self::Field)
    }

    fn value_in<'a>(&self, split: &'a SplitRow) -> &'a str {
        match self {
            Self::Field(position) => &split.fields[*position].value,
            Self::Residual => split.residual.text(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvaluationReport {
    pub recipe: String,
    pub gold_file: String,
    pub rows: usize,
    pub row_accuracy: f64,
    pub columns: Vec<ColumnAccuracy>,
    pub mismatches: Vec<Mismatch>,
}

impl EvaluationReport {
    pub const DEFAULT_MIN_ROW_ACCURACY: f64 = 0.9;

    pub fn meets(&self, min_row_accuracy: f64) -> bool {
        self.row_accuracy >= min_row_accuracy
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ColumnAccuracy {
    pub column: String,
    pub produced: bool,
    pub correct: usize,
    pub accuracy: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mismatch {
    pub line: usize,
    pub column: String,
    pub original: String,
    pub expected: String,
    pub actual: String,
}
