use crate::recipe::InputSettings;
use crate::split::{CompiledRecipe, CompiledStep, FieldOutcome, FieldStatus, StepExtraction};
use crate::working_sample::{PreviewRow, PreviewRows};
use std::collections::HashMap;
use std::sync::Arc;

/// Every row of the reviewed column as `apply` would split it with the recipe so far, and what
/// the open rule would take from it. The review finds and ranks its proposals on a sample; this
/// is for looking at all rows and counting them.
pub struct WholeColumn {
    values: Arc<[String]>,
    input: InputSettings,
    recipe: CompiledRecipe,
    rule: Option<CompiledStep>,
    residual_column: String,
}

impl WholeColumn {
    const ROWS_BETWEEN_CHECKS: usize = 4096;

    pub(crate) fn new(
        values: Arc<[String]>,
        input: InputSettings,
        recipe: CompiledRecipe,
        rule: Option<CompiledStep>,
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

    pub fn residual_column(&self) -> &str {
        &self.residual_column
    }

    /// The row as the review shows it: read with the recipe's input settings, split by the
    /// recipe, and what the open rule would take.
    pub fn row(&self, row: usize) -> PreviewRow {
        let cell = self.input.read_cell(&self.values[row]);
        let recipe_spans = self.recipe.covered_spans(&cell);
        PreviewRow::of(&cell, &self.recipe, recipe_spans, self.extract(&cell))
    }

    fn extract(&self, cell: &str) -> Option<StepExtraction> {
        self.rule.as_ref().map(|rule| rule.extract(cell))
    }

    /// The rows of each filter and of each value the open rule writes, over every row; `None`
    /// when there is no open rule or when the count is no longer wanted.
    pub fn outcomes(&self, still_wanted: impl Fn() -> bool) -> Option<RuleOutcomes> {
        self.rule.as_ref()?;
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
            let extraction = self.extract(&cell);
            outcomes.count(row, extraction.as_ref());
            let written = extraction
                .and_then(|extraction| extraction.field)
                .and_then(ValueRows::written_value);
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
    fn count(&mut self, row: usize, extraction: Option<&StepExtraction>) {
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
