use crate::csv_source::ColumnSample;
use crate::error::Result;
use crate::identity::ProposalId;
use crate::project::ProposalSettings;
use crate::proposers::{
    CategoryProposer, LiteralProposer, ProposalContext, Proposer, ShapeProposer,
};
use crate::rule::{RuleDefinition, RuleMatch};
use crate::shape::{Anchors, Shape, UnitSuffixes};
use crate::split::CompiledStep;
use crate::step::{CreationStats, ProposalKind, Step};
use crate::text::{Span, SpanRelations, TextSignature, Token, Tokenizer};
use rayon::prelude::*;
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
    cells: Vec<String>,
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
        let cells = sample.cells().to_vec();
        let min_support = Self::min_support_for(cells.len());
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
        let mut rows_by_token: BTreeMap<&str, usize> = BTreeMap::new();
        for tokens in &self.tokens {
            let distinct: BTreeSet<&str> = tokens
                .iter()
                .map(|analyzed| analyzed.token.text.as_str())
                .collect();
            for token in distinct {
                *rows_by_token.entry(token).or_default() += 1;
            }
        }
        ValueCount::top(
            rows_by_token
                .into_iter()
                .map(|(value, rows)| (value.to_string(), rows)),
            limit,
        )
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
}

impl Candidate {
    pub fn id(&self) -> ProposalId {
        ProposalId::from_content(&format!(
            "{}\n{}",
            self.kind.label(),
            self.rule.content_key()
        ))
    }

    pub fn provisional_step(&self, source: &str, missing_value: &str) -> Step {
        let mut step = Step::with_rule(self.kind.step_kind(), "", source, self.rule.clone());
        if let Some(extraction) = step.value_extraction_mut() {
            extraction.missing_value = missing_value.to_string();
        }
        step
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueCount {
    pub value: String,
    pub rows: usize,
}

impl ValueCount {
    pub fn top(counts: impl Iterator<Item = (String, usize)>, limit: usize) -> Vec<Self> {
        let mut counts: Vec<Self> = counts.map(|(value, rows)| Self { value, rows }).collect();
        counts.sort_by(|first, second| {
            second
                .rows
                .cmp(&first.rows)
                .then_with(|| first.value.cmp(&second.value))
        });
        counts.truncate(limit);
        counts
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub cell: String,
    pub spans: Vec<Span>,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PatternStats {
    pub coverage: f64,
    pub uniqueness: f64,
    pub matched_rows: usize,
    pub ambiguous_rows: usize,
    pub out_of_range_rows: usize,
    pub distinct_values: usize,
    pub top_values: Vec<ValueCount>,
    pub examples: Vec<Example>,
    pub non_matching: Vec<String>,
    pub signatures: Vec<String>,
}

impl PatternStats {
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
    rejected_by_range: bool,
}

impl RowMatches {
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
                    rejected_by_range: !extraction.rejected_by_range.is_empty(),
                    matches: extraction.matches,
                }
            })
            .collect();
        Self { rows }
    }

    pub fn measure(&self, cells: &[String], covered: &[Vec<Span>]) -> (PatternStats, RowSpans) {
        let mut stats = PatternStats::default();
        let mut spans = RowSpans::new();
        let mut value_rows: BTreeMap<String, usize> = BTreeMap::new();
        let mut signatures: BTreeMap<String, usize> = BTreeMap::new();
        let mut rows_with_new_values = Vec::new();
        let mut rows_with_repeated_values = Vec::new();
        let mut example_values = BTreeSet::new();
        for (row, matches) in self.rows.iter().enumerate() {
            let open = matches.open(&covered[row]);
            if open.is_empty() {
                if matches.rejected_by_range {
                    stats.out_of_range_rows += 1;
                }
                if stats.non_matching.len() < NON_MATCHING_EXAMPLES {
                    stats.non_matching.push(cells[row].clone());
                }
                continue;
            }
            stats.matched_rows += 1;
            if open.len() > 1 {
                stats.ambiguous_rows += 1;
            }
            let row_values: BTreeSet<&str> =
                open.iter().map(|found| found.value.as_str()).collect();
            for value in row_values {
                *value_rows.entry(value.to_string()).or_default() += 1;
            }
            for found in &open {
                let signature = TextSignature::of(&cells[row][found.span.clone()]);
                *signatures
                    .entry(signature.as_str().to_string())
                    .or_default() += 1;
                spans.push((row, found.span.clone()));
            }
            if example_values.insert(open[0].value.clone()) {
                rows_with_new_values.push(row);
            } else {
                rows_with_repeated_values.push(row);
            }
        }
        stats.examples = rows_with_new_values
            .into_iter()
            .chain(rows_with_repeated_values)
            .take(EXAMPLES)
            .map(|row| self.example(row, &cells[row], &covered[row]))
            .collect();
        stats.coverage = crate::share(stats.matched_rows, cells.len());
        stats.uniqueness = crate::share(
            stats.matched_rows - stats.ambiguous_rows,
            stats.matched_rows,
        );
        stats.distinct_values = value_rows.len();
        stats.top_values = ValueCount::top(value_rows.into_iter(), TOP_VALUES);
        stats.signatures = ValueCount::top(signatures.into_iter(), STORED_SIGNATURES)
            .into_iter()
            .map(|count| count.value)
            .collect();
        (stats, spans)
    }

    pub fn value_counts(&self, covered: &[Vec<Span>]) -> Vec<ValueCount> {
        let mut value_rows: BTreeMap<String, usize> = BTreeMap::new();
        for (row, matches) in self.rows.iter().enumerate() {
            let row_values: BTreeSet<&str> = matches
                .open(&covered[row])
                .into_iter()
                .map(|found| found.value.as_str())
                .collect();
            for value in row_values {
                *value_rows.entry(value.to_string()).or_default() += 1;
            }
        }
        ValueCount::top(value_rows.into_iter(), usize::MAX)
    }

    fn example(&self, row: usize, cell: &str, covered: &[Span]) -> Example {
        let open = self.rows[row].open(covered);
        Example {
            cell: cell.to_string(),
            spans: open.iter().map(|found| found.span.clone()).collect(),
            value: open
                .first()
                .map(|found| found.value.clone())
                .unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Proposal {
    pub id: ProposalId,
    pub candidate: Candidate,
    pub stats: PatternStats,
    pub score: f64,
    pub alternatives: Vec<Proposal>,
    pub(crate) spans: RowSpans,
}

impl Proposal {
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
    base_dir: PathBuf,
    cache: BTreeMap<ProposalId, Arc<MatchTable>>,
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
            base_dir: base_dir.to_path_buf(),
            cache: BTreeMap::new(),
        }
    }

    pub fn propose(
        &mut self,
        sample: &AnalyzedSample,
        covered: &[Vec<Span>],
        is_excluded: impl Fn(&ProposalId) -> bool,
    ) -> Vec<Proposal> {
        let context = ProposalContext::new(sample, covered, &self.settings);
        let mut candidates: BTreeMap<ProposalId, Candidate> = BTreeMap::new();
        for proposer in &self.proposers {
            for candidate in proposer.propose(&context) {
                let id = candidate.id();
                if !is_excluded(&id) {
                    candidates.entry(id).or_insert(candidate);
                }
            }
        }
        self.fill_cache(&candidates, sample.cells());
        let mut proposals: Vec<Proposal> = candidates
            .into_par_iter()
            .filter_map(|(id, candidate)| {
                let table = self.cache.get(&id)?;
                let (stats, spans) = table.measure(sample.cells(), covered);
                let score = self.ranker.score(candidate.kind, &stats);
                Some(Proposal {
                    id,
                    candidate,
                    stats,
                    score,
                    alternatives: Vec::new(),
                    spans,
                })
            })
            .filter(|proposal| proposal.stats.coverage >= self.settings.min_coverage)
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
        Self::merge_duplicates(proposals)
    }

    fn fill_cache(&mut self, candidates: &BTreeMap<ProposalId, Candidate>, cells: &[String]) {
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
