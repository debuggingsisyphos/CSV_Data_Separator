use crate::error::Result;
use crate::identity::ProposalId;
use crate::proposal::{
    AnalyzedSample, Correction, MatchTable, PatternStats, Proposal, ProposalEngine, RowSpans,
    RowTally, SharedClaim, ValueCount,
};
use crate::recipe::{InputSettings, Recipe};
use crate::split::{
    CompiledRecipe, CompiledStep, FieldOutcome, Residual, SharedClaims, StepExtraction,
};
use crate::step::Step;
use crate::text::Span;
use crate::whole_column::WholeColumn;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub struct WorkingSample {
    analyzed: AnalyzedSample,
    engine: ProposalEngine,
    compiled: CompiledRecipe,
    residual_column: String,
    covered: Vec<Vec<Span>>,
    residuals: Vec<Residual>,
}

/// A recipe as applied to the sample, kept to go back to it.
pub(crate) struct AppliedRecipe {
    compiled: CompiledRecipe,
    residual_column: String,
    covered: Vec<Vec<Span>>,
    residuals: Vec<Residual>,
}

impl WorkingSample {
    const TOP_RESIDUAL_TOKENS: usize = 10;

    pub(crate) fn applied(&self) -> AppliedRecipe {
        AppliedRecipe {
            compiled: self.compiled.clone(),
            residual_column: self.residual_column.clone(),
            covered: self.covered.clone(),
            residuals: self.residuals.clone(),
        }
    }

    pub(crate) fn restore(&mut self, applied: AppliedRecipe) {
        self.compiled = applied.compiled;
        self.residual_column = applied.residual_column;
        self.covered = applied.covered;
        self.residuals = applied.residuals;
    }

    pub fn new(analyzed: AnalyzedSample, engine: ProposalEngine, recipe: &Recipe) -> Result<Self> {
        let mut sample = Self {
            compiled: recipe.compile(engine.base_dir())?,
            residual_column: recipe.output.residual_column.clone(),
            analyzed,
            engine,
            covered: Vec::new(),
            residuals: Vec::new(),
        };
        sample.recompute_residuals();
        Ok(sample)
    }

    pub fn apply(&mut self, recipe: &Recipe) -> Result<()> {
        self.compiled = recipe.compile(self.engine.base_dir())?;
        self.residual_column = recipe.output.residual_column.clone();
        self.recompute_residuals();
        Ok(())
    }

    fn recompute_residuals(&mut self) {
        let tokenizer = self.compiled.tokenizer();
        self.covered = self
            .cells()
            .iter()
            .map(|cell| self.compiled.covered_spans(cell))
            .collect();
        self.residuals = self
            .cells()
            .iter()
            .zip(&self.covered)
            .map(|(cell, covered)| Residual::of(cell, covered, tokenizer))
            .collect();
    }

    /// Every row of the column, split as the sample is, with the open rule's step.
    pub(crate) fn whole_column(
        &self,
        values: Arc<[String]>,
        input: InputSettings,
        rule: Option<&Step>,
    ) -> Result<WholeColumn> {
        let rule = rule
            .map(|step| CompiledStep::new(step, self.engine.base_dir()))
            .transpose()?;
        Ok(WholeColumn::new(
            values,
            input,
            self.compiled.clone(),
            rule,
            self.residual_column.clone(),
        ))
    }

    pub fn analyzed(&self) -> &AnalyzedSample {
        &self.analyzed
    }

    pub fn cells(&self) -> &[String] {
        self.analyzed.cells()
    }

    pub fn rows(&self) -> usize {
        self.analyzed.len()
    }

    pub(crate) fn propose(&mut self, is_excluded: impl Fn(&ProposalId) -> bool) -> Vec<Proposal> {
        self.engine
            .propose(&self.analyzed, &self.covered, is_excluded)
    }

    pub(crate) fn measure(&self, step: &Step) -> Result<(PatternStats, RowSpans)> {
        let table = self.engine.match_table(step, self.cells())?;
        let (mut stats, spans) =
            table.measure(self.cells(), &self.covered, self.analyzed.counted_rows());
        if step.output_column().is_some() {
            stats.shared_claims = self.shared_claims(&table);
        }
        Ok((stats, spans))
    }

    /// The recipe's columns whose steps take some of the text this table's step takes.
    fn shared_claims(&self, table: &MatchTable) -> Vec<SharedClaim> {
        let columns = self.compiled.output_columns();
        let mut rows = vec![0; columns.len()];
        let counted = &self.cells()[..self.analyzed.counted_rows()];
        for (row, cell) in counted.iter().enumerate() {
            let taken = table.spans_in(row);
            if taken.is_empty() {
                continue;
            }
            for (column, claimed) in self.compiled.claims(cell).iter().enumerate() {
                if SharedClaims::overlap(&taken, claimed) {
                    rows[column] += 1;
                }
            }
        }
        columns
            .into_iter()
            .zip(rows)
            .filter(|&(_, rows)| rows > 0)
            .map(|(column, rows)| SharedClaim {
                column: column.to_string(),
                rows,
            })
            .collect()
    }

    pub(crate) fn corrections(&self, step: &Step) -> Result<Vec<Correction>> {
        let table = self.engine.match_table(step, self.cells())?;
        Ok(table.corrections(self.cells(), &self.covered))
    }

    pub(crate) fn value_counts(&self, step: &Step) -> Result<Vec<ValueCount>> {
        let table = self.engine.match_table(step, self.cells())?;
        Ok(table.value_counts(&self.covered))
    }

    pub fn residual_summary(&self) -> ResidualSummary {
        let mut tokens = RowTally::default();
        for residual in &self.residuals {
            residual.count_tokens(&mut tokens, self.compiled.tokenizer());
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
        crate::share(non_empty, self.rows())
    }

    fn spans_by_row(spans: &RowSpans) -> BTreeMap<usize, Vec<Span>> {
        let mut spans_by_row: BTreeMap<usize, Vec<Span>> = BTreeMap::new();
        for (row, span) in spans {
            spans_by_row.entry(*row).or_default().push(span.clone());
        }
        spans_by_row
    }

    pub(crate) fn split_share(&self, additional: &RowSpans) -> f64 {
        let spans_by_row = Self::spans_by_row(additional);
        let mut covered = 0;
        let mut total = 0;
        for (row, cell) in self.cells().iter().enumerate() {
            let spans: Vec<&Span> = self.covered[row]
                .iter()
                .chain(spans_by_row.get(&row).into_iter().flatten())
                .collect();
            for (index, character) in cell.char_indices() {
                if !character.is_alphanumeric() {
                    continue;
                }
                total += 1;
                if spans.iter().any(|span| span.contains(&index)) {
                    covered += 1;
                }
            }
        }
        crate::share(covered, total)
    }

    pub(crate) fn non_empty_residual_share_with(&self, additional: &RowSpans) -> f64 {
        let spans_by_row = Self::spans_by_row(additional);
        let non_empty = (0..self.rows())
            .filter(|row| match spans_by_row.get(row) {
                None => !self.residuals[*row].is_empty(),
                Some(spans) => !self.residual_after(*row, spans).is_empty(),
            })
            .count();
        crate::share(non_empty, self.rows())
    }

    /// The row's residual once the given spans are taken as well, as accepting a proposal would.
    fn residual_after(&self, row: usize, taken: &[Span]) -> Residual {
        let covered: Vec<Span> = self.covered[row].iter().chain(taken).cloned().collect();
        Residual::of(&self.cells()[row], &covered, self.compiled.tokenizer())
    }

    pub(crate) fn residual_hint(&self) -> Option<ResidualHint> {
        ResidualHint::assess(&self.residuals)
    }

    pub(crate) fn preview(
        &self,
        proposed: Option<&Step>,
        rows: usize,
        selection: PreviewRows,
    ) -> Result<Preview> {
        let proposed = proposed
            .map(|step| CompiledStep::new(step, self.engine.base_dir()))
            .transpose()?;
        let extract = |row: usize| {
            proposed
                .as_ref()
                .map(|step| step.extract(&self.cells()[row]))
        };
        let chosen: Vec<(usize, Option<StepExtraction>)> = match selection {
            PreviewRows::All => {
                let shown = rows.min(self.rows());
                (0..shown)
                    .map(|position| position * self.rows() / shown)
                    .map(|row| (row, extract(row)))
                    .collect()
            }
            PreviewRows::WithoutMatch | PreviewRows::NeedingAttention | PreviewRows::Corrected => {
                (0..self.rows())
                    .map(|row| (row, extract(row)))
                    .filter(|(_, extraction)| selection.selects(extraction.as_ref()))
                    .take(rows)
                    .collect()
            }
        };
        let preview_rows = chosen
            .into_iter()
            .map(|(row, extraction)| {
                PreviewRow::of(
                    &self.cells()[row],
                    &self.compiled,
                    self.covered[row].clone(),
                    extraction,
                )
            })
            .collect();
        Ok(Preview {
            columns: self
                .compiled
                .output_columns()
                .into_iter()
                .map(str::to_string)
                .collect(),
            residual_column: self.residual_column.clone(),
            rows: preview_rows,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResidualSummary {
    pub non_empty_share: f64,
    pub top_tokens: Vec<ValueCount>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResidualHint {
    pub non_empty_share: f64,
    pub contiguous_share: f64,
    pub dominant_share: f64,
    pub examples: Vec<String>,
}

impl ResidualHint {
    const MIN_NON_EMPTY_SHARE: f64 = 0.7;
    const MIN_CONTIGUOUS_SHARE: f64 = 0.8;
    const MAX_DOMINANT_SHARE: f64 = 0.5;
    const EXAMPLES: usize = 3;

    fn assess(residuals: &[Residual]) -> Option<Self> {
        let non_empty: Vec<&Residual> = residuals
            .iter()
            .filter(|residual| !residual.is_empty())
            .collect();
        let contiguous = non_empty
            .iter()
            .filter(|residual| residual.is_contiguous())
            .count();
        let mut texts = RowTally::default();
        for residual in &non_empty {
            texts.count(residual.text());
        }
        let mut seen = BTreeSet::new();
        let examples = non_empty
            .iter()
            .map(|residual| residual.text())
            .filter(|text| seen.insert(*text))
            .take(Self::EXAMPLES)
            .map(str::to_string)
            .collect();
        let hint = Self {
            non_empty_share: crate::share(non_empty.len(), residuals.len()),
            contiguous_share: crate::share(contiguous, non_empty.len()),
            dominant_share: crate::share(texts.most_frequent(), non_empty.len()),
            examples,
        };
        let looks_like_one_field = hint.non_empty_share >= Self::MIN_NON_EMPTY_SHARE
            && hint.contiguous_share >= Self::MIN_CONTIGUOUS_SHARE
            && hint.dominant_share <= Self::MAX_DOMINANT_SHARE;
        looks_like_one_field.then_some(hint)
    }
}

/// The rows a preview shows: all of them (in a preview of a few rows, spread evenly over the
/// sample), or those the open rule finds nothing in, those needing attention, or the corrected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewRows {
    #[default]
    All,
    WithoutMatch,
    NeedingAttention,
    Corrected,
}

impl PreviewRows {
    pub const ALL: [Self; 4] = [
        Self::All,
        Self::WithoutMatch,
        Self::NeedingAttention,
        Self::Corrected,
    ];

    pub(crate) fn selects(self, extraction: Option<&StepExtraction>) -> bool {
        let Some(extraction) = extraction else {
            return false;
        };
        match self {
            Self::All => true,
            Self::WithoutMatch => {
                extraction.matches.is_empty() && extraction.rejected_by_range.is_empty()
            }
            Self::NeedingAttention => {
                !extraction.rejected_by_range.is_empty()
                    || extraction
                        .field
                        .as_ref()
                        .is_some_and(|field| field.status.needs_attention())
            }
            Self::Corrected => extraction.matches.iter().any(|found| found.corrected),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preview {
    pub columns: Vec<String>,
    pub residual_column: String,
    pub rows: Vec<PreviewRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreviewRow {
    pub original: String,
    pub recipe_spans: Vec<Span>,
    pub proposal_spans: Vec<Span>,
    /// What `apply` writes into the recipe's columns.
    pub values: Vec<FieldOutcome>,
    /// What `apply` would write into the proposed column.
    pub proposed: Option<FieldOutcome>,
    pub residual: String,
}

impl PreviewRow {
    /// A cell as the recipe splits it, with what the open rule would take from it.
    pub(crate) fn of(
        cell: &str,
        recipe: &CompiledRecipe,
        recipe_spans: Vec<Span>,
        extraction: Option<StepExtraction>,
    ) -> Self {
        let proposal_spans: Vec<Span> = extraction
            .as_ref()
            .map(|extraction| extraction.covered().collect())
            .unwrap_or_default();
        let covered: Vec<Span> = recipe_spans
            .iter()
            .chain(&proposal_spans)
            .cloned()
            .collect();
        Self {
            original: cell.to_string(),
            residual: Residual::of(cell, &covered, recipe.tokenizer())
                .text()
                .to_string(),
            values: recipe.split(cell).fields,
            recipe_spans,
            proposal_spans,
            proposed: extraction.and_then(|extraction| extraction.field),
        }
    }
}
