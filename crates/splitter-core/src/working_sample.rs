use crate::error::Result;
use crate::identity::ProposalId;
use crate::proposal::{
    AnalyzedSample, PatternStats, Proposal, ProposalEngine, RowSpans, ValueCount,
};
use crate::recipe::Recipe;
use crate::split::{CompiledRecipe, CompiledStep, Residual};
use crate::step::Step;
use crate::text::Span;
use std::collections::{BTreeMap, BTreeSet};

pub struct WorkingSample {
    analyzed: AnalyzedSample,
    engine: ProposalEngine,
    compiled: CompiledRecipe,
    residual_column: String,
    covered: Vec<Vec<Span>>,
    residuals: Vec<Residual>,
}

impl WorkingSample {
    const TOP_RESIDUAL_TOKENS: usize = 10;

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
        Ok(table.measure(self.cells(), &self.covered))
    }

    pub(crate) fn value_counts(&self, step: &Step) -> Result<Vec<ValueCount>> {
        let table = self.engine.match_table(step, self.cells())?;
        Ok(table.value_counts(&self.covered))
    }

    pub fn residual_summary(&self) -> ResidualSummary {
        let mut rows_by_token: BTreeMap<String, usize> = BTreeMap::new();
        for residual in &self.residuals {
            let tokens: BTreeSet<String> = self
                .compiled
                .tokenizer()
                .tokenize(residual.text())
                .into_iter()
                .map(|token| token.text)
                .collect();
            for token in tokens {
                *rows_by_token.entry(token).or_default() += 1;
            }
        }
        ResidualSummary {
            non_empty_share: self.non_empty_residual_share(),
            top_tokens: ValueCount::top(rows_by_token.into_iter(), Self::TOP_RESIDUAL_TOKENS),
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

    pub(crate) fn non_empty_residual_share_with(&self, additional: &RowSpans) -> f64 {
        let mut spans_by_row: BTreeMap<usize, Vec<Span>> = BTreeMap::new();
        for (row, span) in additional {
            spans_by_row.entry(*row).or_default().push(span.clone());
        }
        let non_empty = (0..self.rows())
            .filter(|row| match spans_by_row.get(row) {
                None => !self.residuals[*row].is_empty(),
                Some(spans) => {
                    let covered: Vec<Span> =
                        self.covered[*row].iter().chain(spans).cloned().collect();
                    !Residual::of(&self.cells()[*row], &covered, self.compiled.tokenizer())
                        .is_empty()
                }
            })
            .count();
        crate::share(non_empty, self.rows())
    }

    pub(crate) fn residual_hint(&self) -> Option<ResidualHint> {
        ResidualHint::assess(&self.residuals)
    }

    pub(crate) fn preview(&self, proposed: Option<&Step>, rows: usize) -> Result<Preview> {
        let proposed = proposed
            .map(|step| CompiledStep::new(step, self.engine.base_dir()))
            .transpose()?;
        let shown = rows.min(self.rows());
        let preview_rows = (0..shown)
            .map(|position| position * self.rows() / shown)
            .map(|row| {
                let cell = &self.cells()[row];
                let split = self.compiled.split(cell);
                PreviewRow {
                    original: cell.clone(),
                    values: split.fields.into_iter().map(|field| field.value).collect(),
                    proposed: proposed
                        .as_ref()
                        .and_then(|step| step.extract(cell).field)
                        .map(|field| field.value),
                    residual: split.residual.text().to_string(),
                }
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
        let mut rows_by_text: BTreeMap<&str, usize> = BTreeMap::new();
        for residual in &non_empty {
            *rows_by_text.entry(residual.text()).or_default() += 1;
        }
        let most_frequent = rows_by_text.values().copied().max().unwrap_or_default();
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
            dominant_share: crate::share(most_frequent, non_empty.len()),
            examples,
        };
        let looks_like_one_field = hint.non_empty_share >= Self::MIN_NON_EMPTY_SHARE
            && hint.contiguous_share >= Self::MIN_CONTIGUOUS_SHARE
            && hint.dominant_share <= Self::MAX_DOMINANT_SHARE;
        looks_like_one_field.then_some(hint)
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
    pub values: Vec<String>,
    pub proposed: Option<String>,
    pub residual: String,
}
