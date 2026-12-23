use crate::error::Result;
use crate::identity::{ProposalId, StepId};
use crate::proposal::{
    AnalyzedSample, Correction, MatchTable, PatternStats, Proposal, ProposalEngine, RowSpans,
    RowTally, ValueCount,
};
use crate::recipe::{InputSettings, Recipe};
use crate::row_reading::{ReadRow, SourcedStep, StepSource};
use crate::source_rows::{ResidualSummary, SourceRows};
use crate::split::{CompiledRecipe, FieldOutcome, Residual, StepExtraction};
use crate::step::Step;
use crate::text::Span;
use crate::whole_column::WholeColumn;
use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

/// A column of text a step extracts, which can be searched for rules of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedColumn {
    pub step: StepId,
    pub name: String,
}

/// A column that gets other values in so many rows because a step it depends on is changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnChange {
    pub column: String,
    pub rows: usize,
}

/// The search for rules in one column, the input column or an extracted one.
struct SourceSearch {
    analyzed: AnalyzedSample,
    engine: ProposalEngine,
}

impl SourceSearch {
    /// Whether the search was made for this column with these cells.
    fn covers(&self, column: &str, rows: &SourceRows) -> bool {
        self.engine.source_column() == column && self.analyzed.cells() == &rows.cells()[..]
    }

    fn propose(
        &mut self,
        rows: &SourceRows,
        is_excluded: impl Fn(&ProposalId) -> bool,
    ) -> Vec<Proposal> {
        self.engine
            .propose(&self.analyzed, rows.covered(), is_excluded)
    }
}

/// A recipe as applied to the sample: every column its steps read or could read.
pub(crate) struct AppliedRecipe {
    compiled: CompiledRecipe,
    residual_column: String,
    input: SourceRows,
    extracted: BTreeMap<String, SourceRows>,
}

impl AppliedRecipe {
    fn of(recipe: &Recipe, base_dir: &Path, sample: &AnalyzedSample) -> Result<Self> {
        let compiled = recipe.compile(base_dir)?;
        let counted_rows = sample.counted_rows();
        let rows: Vec<ReadRow> = sample
            .cells()
            .par_iter()
            .map(|cell| compiled.read(cell))
            .collect();
        let extracted = compiled
            .extracted_columns()
            .map(|(column, source)| {
                let rows = SourceRows::of_extracted(&rows, source, counted_rows, &compiled);
                (column.to_string(), rows)
            })
            .collect();
        let cells = Arc::clone(sample.shared_cells());
        Ok(Self {
            input: SourceRows::of_input(cells, &rows, counted_rows, &compiled),
            extracted,
            residual_column: recipe.output.residual_column.clone(),
            compiled,
        })
    }

    /// The rows of a column a step reads.
    fn rows_of(&self, column: &str) -> Result<&SourceRows> {
        match self.compiled.source_named(column)? {
            StepSource::Input => Ok(&self.input),
            StepSource::Extracted(_) => Ok(&self.extracted[column]),
        }
    }
}

pub struct WorkingSample {
    input_search: SourceSearch,
    extracted_searches: BTreeMap<StepId, SourceSearch>,
    applied: Arc<AppliedRecipe>,
}

impl WorkingSample {
    pub(crate) fn applied(&self) -> Arc<AppliedRecipe> {
        Arc::clone(&self.applied)
    }

    pub(crate) fn restore(&mut self, applied: Arc<AppliedRecipe>) {
        self.applied = applied;
    }

    pub fn new(analyzed: AnalyzedSample, engine: ProposalEngine, recipe: &Recipe) -> Result<Self> {
        let applied = AppliedRecipe::of(recipe, engine.base_dir(), &analyzed)?;
        Ok(Self {
            input_search: SourceSearch { analyzed, engine },
            extracted_searches: BTreeMap::new(),
            applied: Arc::new(applied),
        })
    }

    pub fn apply(&mut self, recipe: &Recipe) -> Result<()> {
        let applied = AppliedRecipe::of(recipe, self.base_dir(), self.analyzed())?;
        self.applied = Arc::new(applied);
        Ok(())
    }

    fn base_dir(&self) -> &Path {
        self.input_search.engine.base_dir()
    }

    /// Every row of the column, split as the sample is, with the open rule's step.
    pub(crate) fn whole_column(
        &self,
        values: Arc<[String]>,
        input: InputSettings,
        rule: Option<&Step>,
    ) -> Result<WholeColumn> {
        Ok(WholeColumn::new(
            values,
            input,
            self.applied.compiled.clone(),
            self.open_rule(rule)?,
            self.applied.residual_column.clone(),
        ))
    }

    fn open_rule(&self, rule: Option<&Step>) -> Result<Option<SourcedStep>> {
        rule.map(|step| self.applied.compiled.sourced(step, self.base_dir()))
            .transpose()
    }

    pub fn analyzed(&self) -> &AnalyzedSample {
        &self.input_search.analyzed
    }

    pub fn cells(&self) -> &[String] {
        self.analyzed().cells()
    }

    pub fn rows(&self) -> usize {
        self.analyzed().len()
    }

    /// The proposals for the input column, then those for each extracted column that is
    /// searched as well. They are ranked within their column, not against other columns.
    pub(crate) fn propose(
        &mut self,
        searched: &[ExtractedColumn],
        is_excluded: impl Fn(&ProposalId) -> bool,
    ) -> Vec<Vec<Proposal>> {
        let applied = Arc::clone(&self.applied);
        let mut by_source = vec![self.input_search.propose(&applied.input, &is_excluded)];
        self.extracted_searches
            .retain(|id, _| searched.iter().any(|column| column.step == *id));
        for ExtractedColumn { step, name } in searched {
            let Some(rows) = applied.extracted.get(name) else {
                continue;
            };
            let known = self
                .extracted_searches
                .remove(step)
                .filter(|search| search.covers(name, rows));
            let mut search = known.unwrap_or_else(|| SourceSearch {
                analyzed: AnalyzedSample::of_cells(
                    Arc::clone(rows.cells()),
                    rows.counted_rows(),
                    applied.compiled.tokenizer(),
                ),
                engine: self.input_search.engine.for_extracted(name, step),
            });
            by_source.push(search.propose(rows, &is_excluded));
            self.extracted_searches.insert(step.clone(), search);
        }
        by_source
    }

    /// How a rule does on the rows of the column it reads.
    fn table_of(&self, step: &Step) -> Result<(&SourceRows, MatchTable)> {
        let rows = self.applied.rows_of(step.source())?;
        let engine = &self.input_search.engine;
        Ok((rows, engine.match_table(step, rows.cells())?))
    }

    pub(crate) fn measure(&self, step: &Step) -> Result<(PatternStats, RowSpans)> {
        let (rows, table) = self.table_of(step)?;
        let (mut stats, spans) = rows.measure(&table);
        if step.output_column().is_some() {
            stats.shared_claims = rows.shared_claims(&table);
        }
        Ok((stats, spans))
    }

    /// In how many counted rows each of these columns gets another value from the changed recipe.
    pub(crate) fn changed_rows(
        &self,
        before: &Recipe,
        after: &Recipe,
        columns: &[&str],
    ) -> Result<Vec<ColumnChange>> {
        let before = before.compile(self.base_dir())?;
        let after = after.compile(self.base_dir())?;
        let place_of = |column: &&str| {
            let mut written = before.output_columns().into_iter();
            written.position(|name| name == *column)
        };
        let places: Vec<usize> = columns.iter().filter_map(place_of).collect();
        let changes_by_row: Vec<Vec<bool>> = self.cells()[..self.analyzed().counted_rows()]
            .par_iter()
            .map(|cell| {
                let (before, after) = (before.read(cell).split(), after.read(cell).split());
                places
                    .iter()
                    .map(|&place| before.fields[place].value != after.fields[place].value)
                    .collect()
            })
            .collect();
        Ok(columns
            .iter()
            .enumerate()
            .map(|(position, column)| ColumnChange {
                column: column.to_string(),
                rows: changes_by_row.iter().filter(|row| row[position]).count(),
            })
            .filter(|change| change.rows > 0)
            .collect())
    }

    /// Whether the rows of an extracted column typically hold several words.
    pub(crate) fn holds_several_words(&self, column: &str) -> bool {
        const SEVERAL: usize = 3;
        const TYPICAL_SHARE: f64 = 0.5;
        let tokenizer = self.applied.compiled.tokenizer();
        self.applied.rows_of(column).is_ok_and(|rows| {
            let cells = rows.cells();
            let with_several = cells
                .iter()
                .filter(|cell| tokenizer.tokenize(cell).len() >= SEVERAL);
            crate::share(with_several.count(), cells.len()) > TYPICAL_SHARE
        })
    }

    /// The counted rows in which a column holds text for a rule to read.
    pub(crate) fn filled_rows(&self, column: &str) -> Result<usize> {
        Ok(self.applied.rows_of(column)?.counted_rows())
    }

    pub(crate) fn corrections(&self, step: &Step) -> Result<Vec<Correction>> {
        let (rows, table) = self.table_of(step)?;
        Ok(rows.corrections(&table))
    }

    pub(crate) fn value_counts(&self, step: &Step) -> Result<Vec<ValueCount>> {
        let (rows, table) = self.table_of(step)?;
        Ok(rows.value_counts(&table))
    }

    pub fn residual_summary(&self) -> ResidualSummary {
        self.applied
            .input
            .residual_summary(self.applied.compiled.tokenizer())
    }

    /// What the rules reading an extracted column leave of it.
    pub(crate) fn residual_summary_of(&self, column: &str) -> Result<ResidualSummary> {
        let rows = self.applied.rows_of(column)?;
        Ok(rows.residual_summary(self.applied.compiled.tokenizer()))
    }

    pub fn non_empty_residual_share(&self) -> f64 {
        self.applied.input.non_empty_residual_share()
    }

    fn covered(&self) -> &[Vec<Span>] {
        self.applied.input.covered()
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
            let spans: Vec<&Span> = self.covered()[row]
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
                None => !self.applied.input.residuals()[*row].is_empty(),
                Some(spans) => !self.residual_after(*row, spans).is_empty(),
            })
            .count();
        crate::share(non_empty, self.rows())
    }

    /// The row's residual once the given spans are taken as well, as accepting a proposal would.
    fn residual_after(&self, row: usize, taken: &[Span]) -> Residual {
        let covered: Vec<Span> = self.covered()[row].iter().chain(taken).cloned().collect();
        Residual::of(
            &self.cells()[row],
            &covered,
            self.applied.compiled.tokenizer(),
        )
    }

    pub(crate) fn residual_hint(&self) -> Option<ResidualHint> {
        ResidualHint::assess(self.applied.input.residuals())
    }

    pub(crate) fn preview(
        &self,
        proposed: Option<&Step>,
        rows: usize,
        selection: PreviewRows,
    ) -> Result<Preview> {
        let compiled = &self.applied.compiled;
        let rule = self.open_rule(proposed)?;
        let read = |row: usize| compiled.read(&self.cells()[row]);
        let chosen: Vec<ReadRow> = match selection {
            PreviewRows::All => {
                let shown = rows.min(self.rows());
                (0..shown)
                    .map(|position| read(position * self.rows() / shown))
                    .collect()
            }
            PreviewRows::WithoutMatch | PreviewRows::NeedingAttention | PreviewRows::Corrected => {
                (0..self.rows())
                    .filter(|&row| {
                        rule.as_ref()
                            .and_then(|rule| rule.extract_from_cell(&self.cells()[row], compiled))
                            .is_some_and(|extraction| selection.selects(&extraction))
                    })
                    .take(rows)
                    .map(read)
                    .collect()
            }
        };
        Ok(Preview {
            columns: compiled
                .output_columns()
                .into_iter()
                .map(str::to_string)
                .collect(),
            residual_column: self.applied.residual_column.clone(),
            rule_reads: proposed
                .map(Step::source)
                .filter(|column| {
                    compiled
                        .source_named(column)
                        .is_ok_and(|source| source != StepSource::Input)
                })
                .map(str::to_string),
            rows: chosen
                .iter()
                .map(|row| PreviewRow::of(row, rule.as_ref()))
                .collect(),
        })
    }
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

    /// Whether the filter shows a row the open rule read and took this from.
    pub(crate) fn selects(self, extraction: &StepExtraction) -> bool {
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
    /// The extracted column the open rule reads; the rows show it and what is left of it.
    pub rule_reads: Option<String>,
    pub rows: Vec<PreviewRow>,
}

/// A row as the review shows it: the text the open rule reads, or the original cell without
/// one, what is taken from it, and what `apply` writes.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewRow {
    pub original: String,
    /// The text the open rule reads, where that is an extracted column.
    pub extracted: Option<String>,
    pub recipe_spans: Vec<Span>,
    pub proposal_spans: Vec<Span>,
    /// What `apply` writes into the recipe's columns.
    pub values: Vec<FieldOutcome>,
    /// What `apply` would write into the proposed column.
    pub proposed: Option<FieldOutcome>,
    pub residual: String,
}

impl PreviewRow {
    /// A row as the recipe splits it, with what the open rule would take from it.
    pub(crate) fn of(row: &ReadRow, rule: Option<&SourcedStep>) -> Self {
        let source = rule.map_or(StepSource::Input, |rule| rule.source);
        let extraction = rule.map(|rule| rule.outcome(row));
        let recipe_spans = row.covered(source);
        let proposal_spans: Vec<Span> = extraction
            .iter()
            .flat_map(StepExtraction::covered)
            .collect();
        let taken: Vec<Span> = recipe_spans
            .iter()
            .chain(&proposal_spans)
            .cloned()
            .collect();
        Self {
            original: row.cell().to_string(),
            extracted: (source != StepSource::Input)
                .then(|| row.text_of(source).unwrap_or_default().to_string()),
            residual: row.residual_after(source, &taken).text().to_string(),
            values: row.split().fields,
            recipe_spans,
            proposal_spans,
            proposed: extraction.and_then(|extraction| extraction.field),
        }
    }

    /// The text the row's spans mark.
    pub fn read_text(&self) -> &str {
        self.extracted.as_deref().unwrap_or(&self.original)
    }
}
