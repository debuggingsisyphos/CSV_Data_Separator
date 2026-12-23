use crate::recipe::InputSettings;
use crate::row_order::{RowOrder, SortDirection};
use crate::row_reading::SourcedStep;
use crate::split::{CompiledRecipe, FieldOutcome, FieldStatus, StepExtraction};
use crate::working_sample::{PreviewRow, PreviewRows};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// A column of the review's table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableColumn {
    /// The text the open rule reads: the cell, or an extracted column.
    Read,
    /// An output column of the recipe, by name.
    Value(String),
    /// What the open rule writes.
    Rule,
    Residual,
}

/// Every row of the reviewed column as `apply` would split it with the recipe so far, and what
/// the open rule would take from it. The review finds and ranks its proposals on a sample; this
/// is for looking at all rows and counting them.
pub struct WholeColumn {
    values: Arc<[String]>,
    input: InputSettings,
    recipe: CompiledRecipe,
    rule: Option<SourcedStep>,
    residual_column: String,
}

impl WholeColumn {
    const ROWS_BETWEEN_CHECKS: usize = 4096;

    pub(crate) fn new(
        values: Arc<[String]>,
        input: InputSettings,
        recipe: CompiledRecipe,
        rule: Option<SourcedStep>,
        residual_column: String,
    ) -> Self {
        Self {
            values,
            input,
            recipe,
            rule,
            residual_column,
        }
    }

    pub fn rows(&self) -> usize {
        self.values.len()
    }

    pub fn has_rule(&self) -> bool {
        self.rule.is_some()
    }

    /// The recipe's output columns, in order.
    pub fn columns(&self) -> Vec<String> {
        self.recipe
            .output_columns()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// The extracted column the open rule reads, if it does not read the whole cell.
    pub fn rule_reads(&self) -> Option<&str> {
        let source = self.rule.as_ref()?.source;
        self.recipe
            .extracted_columns()
            .find(|(_, extracted)| *extracted == source)
            .map(|(column, _)| column)
    }

    pub fn residual_column(&self) -> &str {
        &self.residual_column
    }

    /// The row as the review shows it: read with the recipe's input settings, split by the
    /// recipe, and what the open rule would take.
    pub fn row(&self, row: usize) -> PreviewRow {
        let cell = self.input.read_cell(&self.values[row]);
        PreviewRow::of(&self.recipe.read(&cell), self.rule.as_ref())
    }

    pub fn has(&self, column: &TableColumn) -> bool {
        match column {
            TableColumn::Read | TableColumn::Residual => true,
            TableColumn::Value(name) => self.position_of(name).is_some(),
            TableColumn::Rule => self.has_rule(),
        }
    }

    fn position_of(&self, name: &str) -> Option<usize> {
        self.recipe
            .output_columns()
            .iter()
            .position(|column| *column == name)
    }

    /// Every row, sorted by a column of the table; `None` when the order is no longer wanted.
    pub fn sorted_by(
        &self,
        column: &TableColumn,
        direction: SortDirection,
        still_wanted: impl Fn() -> bool + Sync,
    ) -> Option<RowOrder> {
        let position = match column {
            TableColumn::Value(name) => self.position_of(name),
            _ => None,
        };
        let text_of = |shown: PreviewRow| match column {
            TableColumn::Read => shown.extracted.unwrap_or(shown.original),
            TableColumn::Residual => shown.residual,
            TableColumn::Rule => shown.proposed.map_or_else(String::new, |field| field.value),
            TableColumn::Value(_) => position
                .and_then(|position| shown.values.into_iter().nth(position))
                .map_or_else(String::new, |field| field.value),
        };
        let values: Option<Vec<(usize, String)>> = (0..self.rows())
            .into_par_iter()
            .map(|row| still_wanted().then(|| (row, text_of(self.row(row)))))
            .collect();
        Some(RowOrder::sorted(values?, direction))
    }

    /// The rows of each filter and of each value the open rule writes, over every row; `None`
    /// when there is no open rule or when the count is no longer wanted.
    pub fn outcomes(&self, still_wanted: impl Fn() -> bool) -> Option<RuleOutcomes> {
        let rule = self.rule.as_ref()?;
        let mut outcomes = RuleOutcomes::default();
        let mut rows_of_value: HashMap<String, Vec<usize>> = HashMap::new();
        for (row, value) in self.values.iter().enumerate() {
            if row % Self::ROWS_BETWEEN_CHECKS == 0 && !still_wanted() {
                return None;
            }
            let cell = self.input.read_cell(value);
            if cell.trim().is_empty() {
                continue;
            }
            let Some(extraction) = rule.extract_from_cell(&cell, &self.recipe) else {
                continue;
            };
            outcomes.count(row, &extraction);
            let written = extraction.field.and_then(ValueRows::written_value);
            if let Some(value) = written {
                rows_of_value.entry(value).or_default().push(row);
            }
        }
        outcomes.values = ValueRows::ranked(rows_of_value);
        Some(outcomes)
    }
}

/// The rows of one value the open rule writes.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueRows {
    pub value: String,
    pub rows: Vec<usize>,
}

impl ValueRows {
    /// The value `apply` writes into the field: found, or the one written when nothing is found.
    fn written_value(field: FieldOutcome) -> Option<String> {
        let is_written = field.status.has_value() || field.status == FieldStatus::NotMentioned;
        (is_written && !field.value.is_empty()).then_some(field.value)
    }

    /// Most rows first, equal counts in the order of the values.
    fn ranked(rows_of_value: HashMap<String, Vec<usize>>) -> Vec<Self> {
        let mut ranked: Vec<Self> = rows_of_value
            .into_iter()
            .map(|(value, rows)| Self { value, rows })
            .collect();
        ranked.sort_by(|a, b| b.rows.len().cmp(&a.rows.len()).then(a.value.cmp(&b.value)));
        ranked
    }
}

/// What the open rule does with every filled row of the column, by filter and by value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RuleOutcomes {
    without_match: Vec<usize>,
    needing_attention: Vec<usize>,
    corrected: Vec<usize>,
    values: Vec<ValueRows>,
}

impl RuleOutcomes {
    fn count(&mut self, row: usize, extraction: &StepExtraction) {
        for (filter, rows) in [
            (PreviewRows::WithoutMatch, &mut self.without_match),
            (PreviewRows::NeedingAttention, &mut self.needing_attention),
            (PreviewRows::Corrected, &mut self.corrected),
        ] {
            if filter.selects(extraction) {
                rows.push(row);
            }
        }
    }

    /// The rows a filter selects; `None` for the filter that shows every row.
    pub fn rows_of(&self, filter: PreviewRows) -> Option<&[usize]> {
        match filter {
            PreviewRows::All => None,
            PreviewRows::WithoutMatch => Some(&self.without_match),
            PreviewRows::NeedingAttention => Some(&self.needing_attention),
            PreviewRows::Corrected => Some(&self.corrected),
        }
    }

    pub fn values(&self) -> &[ValueRows] {
        &self.values
    }
}
