use crate::proposal::{
    Correction, MatchTable, PatternStats, RowSpans, RowTally, SharedClaim, ValueCount,
};
use crate::row_reading::{ReadRow, StepSource};
use crate::split::{CompiledRecipe, Residual, SharedClaims};
use crate::text::{Span, Tokenizer};
use std::sync::Arc;

/// What one step that writes a column takes from each row of the column it reads.
#[derive(Debug)]
struct ColumnClaims {
    column: String,
    spans_by_row: Vec<Vec<Span>>,
}

/// The sample rows of a column that steps read, the input column or an extracted one, with what
/// the recipe's steps take from it. An extracted column has only the rows it is filled in.
#[derive(Debug)]
pub(crate) struct SourceRows {
    cells: Arc<[String]>,
    counted_rows: usize,
    covered: Vec<Vec<Span>>,
    residuals: Vec<Residual>,
    claims: Vec<ColumnClaims>,
}

impl SourceRows {
    const TOP_RESIDUAL_TOKENS: usize = 10;

    /// The rows of the input column, whose cells are known already.
    pub fn of_input(
        cells: Arc<[String]>,
        rows: &[ReadRow],
        counted_rows: usize,
        recipe: &CompiledRecipe,
    ) -> Self {
        let filled: Vec<&ReadRow> = rows.iter().collect();
        Self::with_cells(cells, &filled, StepSource::Input, counted_rows, recipe)
    }

    pub fn of_extracted(
        rows: &[ReadRow],
        source: StepSource,
        counted_rows: usize,
        recipe: &CompiledRecipe,
    ) -> Self {
        let is_filled = |row: &&ReadRow| row.text_of(source).is_some();
        let filled: Vec<&ReadRow> = rows.iter().filter(is_filled).collect();
        let cells = filled
            .iter()
            .filter_map(|row| row.text_of(source))
            .map(str::to_string)
            .collect();
        let counted_rows = rows[..counted_rows].iter().filter(is_filled).count();
        Self::with_cells(cells, &filled, source, counted_rows, recipe)
    }

    fn with_cells(
        cells: Arc<[String]>,
        rows: &[&ReadRow],
        source: StepSource,
        counted_rows: usize,
        recipe: &CompiledRecipe,
    ) -> Self {
        let columns = recipe.output_columns();
        let mut claims: Vec<ColumnClaims> = recipe
            .columns_reading(source)
            .map(|place| ColumnClaims {
                column: columns[place].to_string(),
                spans_by_row: Vec::with_capacity(rows.len()),
            })
            .collect();
        for row in rows {
            for (column, (_, spans)) in claims.iter_mut().zip(row.column_claims(source)) {
                column.spans_by_row.push(spans);
            }
        }
        Self {
            cells,
            counted_rows,
            covered: rows.iter().map(|row| row.covered(source)).collect(),
            residuals: rows.iter().map(|row| row.residual(source)).collect(),
            claims,
        }
    }

    pub fn cells(&self) -> &Arc<[String]> {
        &self.cells
    }

    /// The rows statistics count; the extra rows after them are only shown.
    pub fn counted_rows(&self) -> usize {
        self.counted_rows
    }

    /// The text of each row the recipe's steps take.
    pub fn covered(&self) -> &[Vec<Span>] {
        &self.covered
    }

    pub fn residuals(&self) -> &[Residual] {
        &self.residuals
    }

    pub fn measure(&self, table: &MatchTable) -> (PatternStats, RowSpans) {
        table.measure(&self.cells, &self.covered, self.counted_rows)
    }

    /// The recipe's columns whose steps take some of the text this table's step takes.
    pub fn shared_claims(&self, table: &MatchTable) -> Vec<SharedClaim> {
        self.claims
            .iter()
            .map(|claimed| SharedClaim {
                column: claimed.column.clone(),
                rows: claimed.spans_by_row[..self.counted_rows]
                    .iter()
                    .enumerate()
                    .filter(|(row, spans)| SharedClaims::overlap(&table.spans_in(*row), spans))
                    .count(),
            })
            .filter(|claim| claim.rows > 0)
            .collect()
    }

    pub fn corrections(&self, table: &MatchTable) -> Vec<Correction> {
        table.corrections(&self.cells, &self.covered)
    }

    pub fn value_counts(&self, table: &MatchTable) -> Vec<ValueCount> {
        table.value_counts(&self.covered)
    }

    pub fn residual_summary(&self, tokenizer: &Tokenizer) -> ResidualSummary {
        let mut tokens = RowTally::default();
        for residual in &self.residuals {
            residual.count_tokens(&mut tokens, tokenizer);
        }
        ResidualSummary {
            non_empty_share: self.non_empty_residual_share(),
            top_tokens: tokens.top(Self::TOP_RESIDUAL_TOKENS),
        }
    }

    pub fn non_empty_residual_share(&self) -> f64 {
        let non_empty = self
            .residuals
            .iter()
            .filter(|residual| !residual.is_empty())
            .count();
        crate::share(non_empty, self.cells.len())
    }
}

/// What the steps leave of a column they read.
#[derive(Debug, Clone, PartialEq)]
pub struct ResidualSummary {
    pub non_empty_share: f64,
    pub top_tokens: Vec<ValueCount>,
}
