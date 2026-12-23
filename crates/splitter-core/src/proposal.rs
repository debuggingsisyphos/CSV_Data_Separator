use crate::csv_source::ColumnSample;
use crate::error::Result;
use crate::identity::{ProposalId, StepId, now_timestamp};
use crate::profile::PartKind;
use crate::project::ProposalSettings;
use crate::proposers::{
    CategoryProposer, LiteralProposer, ProposalContext, Proposer, ShapeProposer,
};
use crate::recipe::DeclinedProposal;
use crate::rule::{RuleDefinition, RuleMatch};
use crate::shape::{Anchors, Shape, UnitSuffixes};
use crate::split::{CompiledStep, FieldOutcome, FieldStatus};
use crate::step::{CreationStats, ProposalKind, Step};
use crate::suggestion::PreparedProposals;
use crate::text::{Span, SpanRelations, TextSignature, Token, Tokenizer};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const TOP_VALUES: usize = 10;
const EXAMPLES: usize = 8;
const NON_MATCHING_EXAMPLES: usize = 5;
const STORED_SIGNATURES: usize = 5;

#[derive(Debug, Clone)]
pub struct AnalyzedToken {
    pub token: Token,
    pub folded: String,
    pub generic: Shape,
    pub anchored: Shape,
    pub anchor: Option<String>,
}

impl AnalyzedToken {
    fn new(token: Token, anchors: &Anchors) -> Self {
        Self {
            folded: token.folded(),
            generic: Shape::generic(&token.text),
            anchored: Shape::anchored(&token.text, anchors),
            anchor: token
                .is_word()
                .then(|| anchors.canonical(&token.text))
                .flatten(),
            token,
        }
    }
}

pub struct AnalyzedSample {
    cells: Arc<[String]>,
    counted_rows: usize,
    tokens: Vec<Vec<AnalyzedToken>>,
    anchors: Anchors,
    units: UnitSuffixes,
    min_support: usize,
}

impl AnalyzedSample {
    const MIN_SUPPORT_ROWS: usize = 20;
    const MIN_SUPPORT_SHARE: f64 = 0.01;
    const MAX_SUPPORT_SHARE: f64 = 0.05;
    const MIN_SUPPORT_FLOOR: usize = 2;

    pub fn analyze(sample: &ColumnSample, tokenizer: &Tokenizer) -> Self {
        Self::of_cells(sample.cells().into(), sample.counted_rows(), tokenizer)
    }

    pub(crate) fn of_cells(
        cells: Arc<[String]>,
        counted_rows: usize,
        tokenizer: &Tokenizer,
    ) -> Self {
        let min_support = Self::min_support_for(counted_rows);
        let raw_tokens: Vec<Vec<Token>> = cells
            .par_iter()
            .map(|cell| tokenizer.tokenize(cell))
            .collect();
        let units = UnitSuffixes::learn(&cells, &raw_tokens, min_support);
        let merged_tokens: Vec<Vec<Token>> = cells
            .par_iter()
            .zip(raw_tokens)
            .map(|(cell, tokens)| units.merge(cell, tokens))
            .collect();
        let anchors = Anchors::collect(&merged_tokens, min_support);
        let tokens = merged_tokens
            .into_par_iter()
            .map(|row| {
                row.into_iter()
                    .map(|token| AnalyzedToken::new(token, &anchors))
                    .collect()
            })
            .collect();
        Self {
            cells,
            counted_rows,
            tokens,
            anchors,
            units,
            min_support,
        }
    }

    fn min_support_for(rows: usize) -> usize {
        let by_share = (rows as f64 * Self::MIN_SUPPORT_SHARE).ceil() as usize;
        let ceiling = (rows as f64 * Self::MAX_SUPPORT_SHARE).ceil() as usize;
        Self::MIN_SUPPORT_ROWS
            .max(by_share)
            .min(ceiling)
            .max(Self::MIN_SUPPORT_FLOOR)
    }

    pub fn cells(&self) -> &[String] {
        &self.cells
    }

    pub(crate) fn shared_cells(&self) -> &Arc<[String]> {
        &self.cells
    }

    /// The rows statistics count; the extra rows after them are only shown.
    pub fn counted_rows(&self) -> usize {
        self.counted_rows
    }

    pub fn tokens(&self, row: usize) -> &[AnalyzedToken] {
        &self.tokens[row]
    }

    pub fn anchors(&self) -> &Anchors {
        &self.anchors
    }

    pub fn units(&self) -> &UnitSuffixes {
        &self.units
    }

    pub fn min_support(&self) -> usize {
        self.min_support
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn top_tokens(&self, limit: usize) -> Vec<ValueCount> {
        let mut tally = RowTally::default();
        for tokens in &self.tokens {
            tally.count_row(tokens.iter().map(|analyzed| analyzed.token.text.as_str()));
        }
        tally.top(limit)
    }

    pub fn average_tokens(&self) -> f64 {
        let total: usize = self.tokens.iter().map(Vec::len).sum();
        crate::share(total, self.cells.len())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub kind: ProposalKind,
    pub rule: RuleDefinition,
    pub proposer: &'static str,
    pub display: String,
    pub suggested_name: Option<String>,
}

impl Candidate {
    /// The identity of the rule on the input column.
    pub fn id(&self) -> ProposalId {
        ProposalId::from_content(&self.content())
    }

    /// The identity of the rule on the column a step extracts, which lasts when the column is
    /// renamed.
    fn id_reading(&self, extracting_step: &StepId) -> ProposalId {
        ProposalId::from_content(&format!("source:{extracting_step}\n{}", self.content()))
    }

    fn content(&self) -> String {
        format!("{}\n{}", self.kind.label(), self.rule.content_key())
    }

    pub fn provisional_step(&self, source: &str, missing_value: &str) -> Step {
        Step::with_rule(self.kind.step_kind(), "", source, self.rule.clone())
            .with_missing_value(missing_value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ValueCount {
    pub value: String,
    pub rows: usize,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RowTally {
    rows_by_value: BTreeMap<String, usize>,
}

impl RowTally {
    pub fn count(&mut self, value: &str) {
        match self.rows_by_value.get_mut(value) {
            Some(rows) => *rows += 1,
            None => {
                self.rows_by_value.insert(value.to_string(), 1);
            }
        }
    }

    pub fn count_row<'v>(&mut self, values: impl IntoIterator<Item = &'v str>) {
        let distinct: BTreeSet<&str> = values.into_iter().collect();
        for value in distinct {
            self.count(value);
        }
    }

    pub fn distinct(&self) -> usize {
        self.rows_by_value.len()
    }

    pub fn counts(&self) -> impl Iterator<Item = (&str, usize)> {
        self.rows_by_value
            .iter()
            .map(|(value, rows)| (value.as_str(), *rows))
    }

    pub fn most_frequent(&self) -> usize {
        self.rows_by_value
            .values()
            .copied()
            .max()
            .unwrap_or_default()
    }

    pub fn top(self, limit: usize) -> Vec<ValueCount> {
        let mut ranked = self.ranked();
        ranked.truncate(limit);
        ranked
    }

    pub fn ranked(self) -> Vec<ValueCount> {
        let mut counts: Vec<ValueCount> = self
            .rows_by_value
            .into_iter()
            .map(|(value, rows)| ValueCount { value, rows })
            .collect();
        counts.sort_by(|first, second| {
            second
                .rows
                .cmp(&first.rows)
                .then_with(|| first.value.cmp(&second.value))
        });
        counts
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub cell: String,
    pub spans: Vec<Span>,
    pub value: String,
}

/// A misspelling in the sample and the value it was taken for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub written: String,
    pub value: String,
    pub rows: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PatternStats {
    /// The share of rows that get a value, as `apply` writes it: rows where several different
    /// values were found get none unless the step picks one.
    pub coverage: f64,
    /// The share of rows with a match whose matches all give the same value.
    pub uniqueness: f64,
    pub matched_rows: usize,
    /// The rows in which the step takes text that no accepted step takes.
    pub new_text_rows: usize,
    pub ambiguous_rows: usize,
    pub out_of_range_rows: usize,
    pub corrected_rows: usize,
    pub distinct_values: usize,
    pub top_values: Vec<ValueCount>,
    pub examples: Vec<Example>,
    pub non_matching: Vec<String>,
    pub signatures: Vec<String>,
    /// The recipe's columns that take some of the same text, as the step would at `apply`.
    pub shared_claims: Vec<SharedClaim>,
}

/// A column of the recipe whose step takes some of the same text as another step, in so many rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedClaim {
    pub column: String,
    pub rows: usize,
}

impl PatternStats {
    /// The share of counted rows in which the step takes text no accepted step takes: how much
    /// of what is left a proposal explains.
    pub fn new_text_share(&self, counted_rows: usize) -> f64 {
        crate::share(self.new_text_rows, counted_rows)
    }

    pub fn creation_stats(&self) -> CreationStats {
        CreationStats {
            coverage: self.coverage,
            uniqueness: self.uniqueness,
            signatures: self.signatures.clone(),
        }
    }
}

pub type RowSpans = Vec<(usize, Span)>;

#[derive(Debug, Clone, Default)]
struct RowMatches {
    matches: Vec<RuleMatch>,
    /// What `apply` writes for the row; none for a step that only removes text.
    field: Option<FieldOutcome>,
}

impl RowMatches {
    fn writes_value(&self) -> bool {
        match &self.field {
            Some(field) => field.status.has_value(),
            None => !self.matches.is_empty(),
        }
    }

    fn has_status(&self, status: FieldStatus) -> bool {
        self.field
            .as_ref()
            .is_some_and(|field| field.status == status)
    }

    fn has_several_values(&self) -> bool {
        let distinct: BTreeSet<&str> = self
            .matches
            .iter()
            .map(|found| found.value.as_str())
            .collect();
        distinct.len() > 1
    }

    fn written_value(&self) -> String {
        match &self.field {
            Some(field) => field.value.clone(),
            None => self
                .matches
                .first()
                .map(|found| found.value.clone())
                .unwrap_or_default(),
        }
    }

    fn spans(&self) -> impl Iterator<Item = Span> + '_ {
        self.matches.iter().map(|found| found.span.clone())
    }

    fn open(&self, covered: &[Span]) -> Vec<&RuleMatch> {
        self.matches
            .iter()
            .filter(|found| !found.span.lies_within_any(covered))
            .collect()
    }
}

#[derive(Debug, Clone, Default)]
pub struct MatchTable {
    rows: Vec<RowMatches>,
}

impl MatchTable {
    pub fn collect(step: &CompiledStep, cells: &[String]) -> Self {
        let rows = cells
            .iter()
            .map(|cell| {
                let extraction = step.extract(cell);
                RowMatches {
                    matches: extraction.matches,
                    field: extraction.field,
                }
            })
            .collect();
        Self { rows }
    }

    /// The statistics over the counted rows as `apply` would write them, and the text taken in
    /// every row that gets a value. Rows are told apart by the text the step takes that no
    /// accepted step takes.
    pub fn measure(
        &self,
        cells: &[String],
        covered: &[Vec<Span>],
        counted_rows: usize,
    ) -> (PatternStats, RowSpans) {
        let mut stats = PatternStats::default();
        let mut spans = RowSpans::new();
        let mut values = RowTally::default();
        let mut signatures = RowTally::default();
        let mut rows_with_new_values = Vec::new();
        let mut rows_with_repeated_values = Vec::new();
        let mut example_values = BTreeSet::new();
        let mut rows_with_matches = 0;
        for (row, matches) in self.rows.iter().enumerate() {
            let takes_new_text = !matches.open(&covered[row]).is_empty();
            if row >= counted_rows {
                if matches.writes_value() {
                    spans.extend(matches.spans().map(|span| (row, span)));
                    rows_with_repeated_values.push(row);
                }
                continue;
            }
            if takes_new_text {
                stats.new_text_rows += 1;
            }
            if !matches.matches.is_empty() {
                rows_with_matches += 1;
            }
            if matches.has_several_values() {
                stats.ambiguous_rows += 1;
            }
            if matches.has_status(FieldStatus::OutOfRange) {
                stats.out_of_range_rows += 1;
            }
            if !matches.writes_value() {
                if matches.matches.is_empty() && stats.non_matching.len() < NON_MATCHING_EXAMPLES {
                    stats.non_matching.push(cells[row].clone());
                }
                continue;
            }
            stats.matched_rows += 1;
            if matches.matches.iter().any(|found| found.corrected) {
                stats.corrected_rows += 1;
            }
            values.count_row(matches.matches.iter().map(|found| found.value.as_str()));
            for found in &matches.matches {
                signatures.count(TextSignature::of(&cells[row][found.span.clone()]).as_str());
                spans.push((row, found.span.clone()));
            }
            if !takes_new_text {
                continue;
            }
            if example_values.insert(matches.written_value()) {
                rows_with_new_values.push(row);
            } else {
                rows_with_repeated_values.push(row);
            }
        }
        stats.examples = rows_with_new_values
            .into_iter()
            .chain(rows_with_repeated_values)
            .take(EXAMPLES)
            .map(|row| self.example(row, &cells[row]))
            .collect();
        stats.coverage = crate::share(stats.matched_rows, counted_rows);
        stats.uniqueness =
            crate::share(rows_with_matches - stats.ambiguous_rows, rows_with_matches);
        stats.distinct_values = values.distinct();
        stats.top_values = values.top(TOP_VALUES);
        stats.signatures = signatures
            .top(STORED_SIGNATURES)
            .into_iter()
            .map(|count| count.value)
            .collect();
        (stats, spans)
    }

    /// All the text the step takes in a row, also where earlier steps took it already; none
    /// where it writes no value, as `apply` takes none there.
    pub(crate) fn spans_in(&self, row: usize) -> Vec<Span> {
        let matches = &self.rows[row];
        if !matches.writes_value() {
            return Vec::new();
        }
        matches.spans().collect()
    }

    /// How often each misspelling was taken for which value, most frequent first.
    pub fn corrections(&self, cells: &[String], covered: &[Vec<Span>]) -> Vec<Correction> {
        let mut rows_by_correction: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for (row, matches) in self.rows.iter().enumerate() {
            let corrected: BTreeSet<(&str, &str)> = matches
                .open(&covered[row])
                .into_iter()
                .filter(|found| found.corrected)
                .map(|found| (&cells[row][found.span.clone()], found.value.as_str()))
                .collect();
            for correction in corrected {
                *rows_by_correction.entry(correction).or_default() += 1;
            }
        }
        let mut corrections: Vec<Correction> = rows_by_correction
            .into_iter()
            .map(|((written, value), rows)| Correction {
                written: written.to_string(),
                value: value.to_string(),
                rows,
            })
            .collect();
        corrections.sort_by_key(|correction| std::cmp::Reverse(correction.rows));
        corrections
    }

    pub fn value_counts(&self, covered: &[Vec<Span>]) -> Vec<ValueCount> {
        let mut values = RowTally::default();
        for (row, matches) in self.rows.iter().enumerate() {
            values.count_row(
                matches
                    .open(&covered[row])
                    .into_iter()
                    .map(|found| found.value.as_str()),
            );
        }
        values.ranked()
    }

    fn example(&self, row: usize, cell: &str) -> Example {
        let matches = &self.rows[row];
        Example {
            cell: cell.to_string(),
            spans: matches.spans().collect(),
            value: matches.written_value(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Proposal {
    pub id: ProposalId,
    /// The column its rule reads.
    pub source: String,
    pub candidate: Candidate,
    pub stats: PatternStats,
    pub score: f64,
    pub alternatives: Vec<Proposal>,
    pub(crate) spans: RowSpans,
}

impl Proposal {
    const JUDGED_MATCHES: usize = 20;

    pub(crate) fn declined_by(&self, user: &str) -> DeclinedProposal {
        DeclinedProposal {
            kind: self.candidate.kind,
            rule: self.candidate.rule.clone(),
            by: user.to_string(),
            at: now_timestamp(),
        }
    }

    /// The kind of part most of the proposal's first matches are.
    pub fn part_kind(&self, cells: &[String]) -> Option<PartKind> {
        let mut kinds: BTreeMap<PartKind, usize> = BTreeMap::new();
        for (row, span) in self.spans.iter().take(Self::JUDGED_MATCHES) {
            *kinds
                .entry(PartKind::of_text(&cells[*row][span.clone()]))
                .or_default() += 1;
        }
        kinds
            .into_iter()
            .max_by_key(|&(_, matches)| matches)
            .map(|(kind, _)| kind)
    }

    fn overlap_with(&self, other: &Proposal) -> f64 {
        let (smaller, larger) = if self.spans.len() <= other.spans.len() {
            (&self.spans, &other.spans)
        } else {
            (&other.spans, &self.spans)
        };
        if smaller.is_empty() {
            return 0.0;
        }
        let mut first_in_row = 0;
        let mut overlapping = 0;
        for (row, span) in smaller {
            while first_in_row < larger.len() && larger[first_in_row].0 < *row {
                first_in_row += 1;
            }
            let overlaps = larger[first_in_row..]
                .iter()
                .take_while(|(other_row, _)| other_row == row)
                .any(|(_, other)| span.overlaps(other));
            if overlaps {
                overlapping += 1;
            }
        }
        crate::share(overlapping, smaller.len())
    }
}

pub trait Ranker: Send + Sync {
    fn score(&self, kind: ProposalKind, stats: &PatternStats) -> f64;
}

pub struct HeuristicRanker;

impl Ranker for HeuristicRanker {
    fn score(&self, _kind: ProposalKind, stats: &PatternStats) -> f64 {
        stats.coverage * stats.uniqueness
    }
}

pub struct ProposalEngine {
    proposers: Vec<Box<dyn Proposer>>,
    ranker: Box<dyn Ranker>,
    settings: ProposalSettings,
    source_column: String,
    /// The step that extracts the column, unless it is the input column.
    extracting_step: Option<StepId>,
    base_dir: PathBuf,
    cache: BTreeMap<ProposalId, Arc<MatchTable>>,
    prepared: PreparedProposals,
}

impl ProposalEngine {
    const MAX_ALTERNATIVES: usize = 3;
    const DUPLICATE_OVERLAP: f64 = 0.9;

    pub fn standard(settings: ProposalSettings, source_column: &str, base_dir: &Path) -> Self {
        let proposers: Vec<Box<dyn Proposer>> = vec![
            Box::new(ShapeProposer),
            Box::new(LiteralProposer),
            Box::new(CategoryProposer),
        ];
        Self::new(
            proposers,
            Box::new(HeuristicRanker),
            settings,
            source_column,
            base_dir,
        )
    }

    pub fn new(
        proposers: Vec<Box<dyn Proposer>>,
        ranker: Box<dyn Ranker>,
        settings: ProposalSettings,
        source_column: &str,
        base_dir: &Path,
    ) -> Self {
        Self {
            proposers,
            ranker,
            settings,
            source_column: source_column.to_string(),
            extracting_step: None,
            base_dir: base_dir.to_path_buf(),
            cache: BTreeMap::new(),
            prepared: PreparedProposals::default(),
        }
    }

    /// The standard engine for a column a step extracts, with the settings of this one.
    pub(crate) fn for_extracted(&self, column: &str, extracting_step: &StepId) -> Self {
        Self {
            extracting_step: Some(extracting_step.clone()),
            ..Self::standard(self.settings.clone(), column, &self.base_dir)
        }
    }

    pub(crate) fn source_column(&self) -> &str {
        &self.source_column
    }

    fn id_of(&self, candidate: &Candidate) -> ProposalId {
        match &self.extracting_step {
            Some(step) => candidate.id_reading(step),
            None => candidate.id(),
        }
    }

    pub fn prepare(&mut self, prepared: PreparedProposals) {
        self.prepared = prepared;
    }

    pub fn propose(
        &mut self,
        sample: &AnalyzedSample,
        covered: &[Vec<Span>],
        is_excluded: impl Fn(&ProposalId) -> bool,
    ) -> Vec<Proposal> {
        let context = ProposalContext::new(sample, covered, &self.settings);
        let mut candidates: BTreeMap<ProposalId, Candidate> = BTreeMap::new();
        let pinned: BTreeSet<ProposalId> = self
            .prepared
            .pinned()
            .iter()
            .map(|pinned| self.id_of(pinned))
            .collect();
        let found = self
            .proposers
            .iter()
            .flat_map(|proposer| proposer.propose(&context))
            .map(|candidate| self.prepared.with_aliases(candidate));
        for candidate in self.prepared.pinned().iter().cloned().chain(found) {
            let id = self.id_of(&candidate);
            if !is_excluded(&id) {
                candidates.entry(id).or_insert(candidate);
            }
        }
        self.cache_round(&candidates, sample.cells());
        let min_coverage = self.settings.min_coverage;
        let mut proposals: Vec<Proposal> = candidates
            .into_par_iter()
            .filter_map(|(id, candidate)| {
                let table = self.cache.get(&id)?;
                let (stats, spans) = table.measure(sample.cells(), covered, sample.counted_rows());
                let score = self.ranker.score(candidate.kind, &stats);
                Some(Proposal {
                    id,
                    source: self.source_column.clone(),
                    candidate,
                    stats,
                    score,
                    alternatives: Vec::new(),
                    spans,
                })
            })
            .filter(|proposal| {
                let is_wanted = pinned.contains(&proposal.id) && !proposal.spans.is_empty();
                is_wanted || proposal.stats.new_text_share(sample.counted_rows()) >= min_coverage
            })
            .collect();
        proposals.sort_by(|first, second| {
            second
                .score
                .total_cmp(&first.score)
                .then_with(|| first.candidate.kind.cmp(&second.candidate.kind))
                .then_with(|| {
                    first
                        .candidate
                        .rule
                        .describe()
                        .cmp(&second.candidate.rule.describe())
                })
        });
        proposals.sort_by_cached_key(|proposal| {
            let is_preferred = self.prepared.prefers(proposal.part_kind(sample.cells()));
            (!pinned.contains(&proposal.id), !is_preferred)
        });
        Self::merge_duplicates(proposals)
    }

    fn cache_round(&mut self, candidates: &BTreeMap<ProposalId, Candidate>, cells: &[String]) {
        self.cache.retain(|id, _| candidates.contains_key(id));
        let missing: Vec<(&ProposalId, &Candidate)> = candidates
            .iter()
            .filter(|(id, _)| !self.cache.contains_key(*id))
            .collect();
        let computed: Vec<(ProposalId, Arc<MatchTable>)> = missing
            .par_iter()
            .filter_map(|(id, candidate)| {
                let step = candidate.provisional_step(&self.source_column, "");
                let compiled = CompiledStep::new(&step, &self.base_dir).ok()?;
                Some((
                    (*id).clone(),
                    Arc::new(MatchTable::collect(&compiled, cells)),
                ))
            })
            .collect();
        self.cache.extend(computed);
    }

    fn merge_duplicates(ranked: Vec<Proposal>) -> Vec<Proposal> {
        let mut kept: Vec<Proposal> = Vec::new();
        for proposal in ranked {
            let duplicate_of = kept
                .iter_mut()
                .find(|existing| existing.overlap_with(&proposal) >= Self::DUPLICATE_OVERLAP);
            match duplicate_of {
                Some(existing) if existing.alternatives.len() < Self::MAX_ALTERNATIVES => {
                    existing.alternatives.push(proposal)
                }
                Some(_) => {}
                None => kept.push(proposal),
            }
        }
        kept
    }

    pub fn match_table(&self, step: &Step, cells: &[String]) -> Result<MatchTable> {
        let compiled = CompiledStep::new(step, &self.base_dir)?;
        Ok(MatchTable::collect(&compiled, cells))
    }

    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_keeps_only_the_tables_of_the_current_round() {
        let values: Vec<String> = ["16GB RAM", "8GB RAM", "32GB RAM", "16GB SSD"]
            .iter()
            .cycle()
            .take(40)
            .map(|value| value.to_string())
            .collect();
        let rows = values.len();
        let sample = ColumnSample::evenly_spaced("Bezeichnung", values, rows);
        let analyzed = AnalyzedSample::analyze(&sample, &Tokenizer::default());
        let no_spans = vec![Vec::new(); rows];
        let mut engine =
            ProposalEngine::standard(ProposalSettings::default(), "Bezeichnung", Path::new("."));

        assert!(!engine.propose(&analyzed, &no_spans, |_| false).is_empty());
        assert!(!engine.cache.is_empty());
        assert!(engine.propose(&analyzed, &no_spans, |_| true).is_empty());
        assert!(engine.cache.is_empty());
    }
}
