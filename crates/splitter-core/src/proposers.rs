use crate::project::ProposalSettings;
use crate::proposal::{AnalyzedSample, AnalyzedToken, Candidate};
use crate::rule::RuleDefinition;
use crate::shape::{NAME_SEPARATOR, Shape, ShapeElement, Spellings};
use crate::spelling::Speller;
use crate::step::ProposalKind;
use crate::text::{Span, SpanRelations};
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

const VALUE_SEPARATOR: &str = " | ";
const CONTEXT_GAP_PATTERN: &str = r"\s+";

#[derive(Debug, Clone, Default)]
struct RowSet(Vec<usize>);

impl RowSet {
    fn add_in_order(&mut self, row: usize) -> bool {
        let is_new = self.0.last() != Some(&row);
        if is_new {
            self.0.push(row);
        }
        is_new
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn shared_with(&self, other: &RowSet) -> usize {
        let (mut first, mut second) = (self.0.iter().peekable(), other.0.iter().peekable());
        let mut shared = 0;
        while let (Some(left), Some(right)) = (first.peek(), second.peek()) {
            match left.cmp(right) {
                std::cmp::Ordering::Less => {
                    first.next();
                }
                std::cmp::Ordering::Greater => {
                    second.next();
                }
                std::cmp::Ordering::Equal => {
                    shared += 1;
                    first.next();
                    second.next();
                }
            }
        }
        shared
    }

    fn union(&self, other: &RowSet) -> RowSet {
        let mut rows: Vec<usize> = self.0.iter().chain(&other.0).copied().collect();
        rows.sort_unstable();
        rows.dedup();
        RowSet(rows)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct DistinctValues<'a> {
    first: Option<&'a str>,
    varies: bool,
}

impl<'a> DistinctValues<'a> {
    fn add(&mut self, value: &'a str) {
        match self.first {
            None => self.first = Some(value),
            Some(first) => self.varies |= first != value,
        }
    }
}

pub trait Proposer: Send + Sync {
    fn propose(&self, context: &ProposalContext) -> Vec<Candidate>;
}

pub struct ProposalContext<'a> {
    sample: &'a AnalyzedSample,
    covered: &'a [Vec<Span>],
    settings: &'a ProposalSettings,
    literals: OnceCell<LiteralTokens<'a>>,
}

impl<'a> ProposalContext<'a> {
    pub fn new(
        sample: &'a AnalyzedSample,
        covered: &'a [Vec<Span>],
        settings: &'a ProposalSettings,
    ) -> Self {
        Self {
            sample,
            covered,
            settings,
            literals: OnceCell::new(),
        }
    }

    pub fn rows(&self) -> usize {
        self.sample.len()
    }

    pub fn share(&self, rows: usize) -> f64 {
        crate::share(rows, self.rows())
    }

    pub fn open_tokens(&self, row: usize) -> impl Iterator<Item = (usize, &'a AnalyzedToken)> + '_ {
        self.sample
            .tokens(row)
            .iter()
            .enumerate()
            .filter(move |(_, analyzed)| !analyzed.token.span.lies_within_any(&self.covered[row]))
    }

    fn literals(&self) -> &LiteralTokens<'a> {
        self.literals.get_or_init(|| LiteralTokens::collect(self))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Neighbor<'a> {
    Preceding(&'a str),
    Following(&'a str),
}

#[derive(Default)]
struct ShapeGroup<'a> {
    rows: RowSet,
    rows_with_repeats: usize,
    occurrences_in_last_row: usize,
    values: DistinctValues<'a>,
    neighbors: BTreeMap<Neighbor<'a>, RowSet>,
}

impl<'a> ShapeGroup<'a> {
    const REPEATED: usize = 2;

    fn record(&mut self, row: usize, value: &'a str) {
        if self.rows.add_in_order(row) {
            self.occurrences_in_last_row = 0;
        }
        self.occurrences_in_last_row += 1;
        if self.occurrences_in_last_row == Self::REPEATED {
            self.rows_with_repeats += 1;
        }
        self.values.add(value);
    }

    fn rows(&self) -> usize {
        self.rows.len()
    }

    fn uniqueness(&self) -> f64 {
        crate::share(self.rows() - self.rows_with_repeats, self.rows())
    }
}

pub struct ShapeProposer;

impl ShapeProposer {
    const NAME: &'static str = "shape";
    const MIN_UNIQUENESS_BEFORE_REFINING: f64 = 0.8;

    fn collect_groups<'a>(context: &ProposalContext<'a>) -> BTreeMap<&'a Shape, ShapeGroup<'a>> {
        let mut groups: BTreeMap<&Shape, ShapeGroup> = BTreeMap::new();
        for row in 0..context.rows() {
            let tokens = context.sample.tokens(row);
            for (index, analyzed) in context.open_tokens(row) {
                if !analyzed.generic.contains_number() {
                    continue;
                }
                let preceding = index
                    .checked_sub(1)
                    .and_then(|previous| tokens[previous].anchor.as_deref())
                    .map(Neighbor::Preceding);
                let following = tokens
                    .get(index + 1)
                    .and_then(|next| next.anchor.as_deref())
                    .map(Neighbor::Following);
                let shapes: BTreeSet<&Shape> = [&analyzed.generic, &analyzed.anchored].into();
                for shape in shapes {
                    let group = groups.entry(shape).or_default();
                    group.record(row, &analyzed.folded);
                    for neighbor in [&preceding, &following].into_iter().flatten() {
                        group
                            .neighbors
                            .entry(neighbor.clone())
                            .or_default()
                            .add_in_order(row);
                    }
                }
            }
        }
        groups
    }

    fn candidate(shape: &Shape) -> Candidate {
        Candidate {
            kind: ProposalKind::Value,
            rule: RuleDefinition::pattern(RuleDefinition::token_pattern(&shape.regex_body())),
            proposer: Self::NAME,
            display: shape.display(),
            suggested_name: shape.unit_name(),
        }
    }

    fn refined_candidate(shape: &Shape, neighbor: &Neighbor) -> Candidate {
        let body = shape.regex_body();
        let (pattern, display, word) = match neighbor {
            Neighbor::Preceding(word) => (
                format!("{}{CONTEXT_GAP_PATTERN}{body}", regex::escape(word)),
                format!("{word} + {}", shape.display()),
                word,
            ),
            Neighbor::Following(word) => (
                format!("{body}{CONTEXT_GAP_PATTERN}{}", regex::escape(word)),
                format!("{} + {word}", shape.display()),
                word,
            ),
        };
        let suggested_name = match shape.unit_name() {
            Some(unit) => format!("{word}{NAME_SEPARATOR}{unit}"),
            None => word.to_string(),
        };
        Candidate {
            kind: ProposalKind::Value,
            rule: RuleDefinition::pattern(RuleDefinition::token_pattern(&pattern)),
            proposer: Self::NAME,
            display,
            suggested_name: Some(suggested_name),
        }
    }
}

impl Proposer for ShapeProposer {
    fn propose(&self, context: &ProposalContext) -> Vec<Candidate> {
        let min_support = context.sample.min_support();
        let groups = Self::collect_groups(context);
        let supported: BTreeMap<&Shape, &ShapeGroup> = groups
            .iter()
            .filter(|(_, group)| group.rows() >= min_support)
            .map(|(shape, group)| (*shape, group))
            .collect();
        let mut candidates = Vec::new();
        for (shape, group) in &supported {
            if group.values.varies {
                candidates.push(Self::candidate(shape));
            }
            if group.uniqueness() < Self::MIN_UNIQUENESS_BEFORE_REFINING {
                for (neighbor, rows) in &group.neighbors {
                    if rows.len() >= min_support {
                        candidates.push(Self::refined_candidate(shape, neighbor));
                    }
                }
            }
            let with_suffix = shape.with_trailing(ShapeElement::Letters);
            if shape.ends_with_number() && supported.contains_key(&with_suffix) {
                candidates.push(Self::candidate(
                    &shape.with_trailing(ShapeElement::OptionalLetters),
                ));
            }
        }
        candidates
    }
}

#[derive(Default)]
struct LiteralTokens<'a> {
    rows: BTreeMap<&'a str, RowSet>,
    token_index_sums: BTreeMap<&'a str, f64>,
    spellings: Spellings<'a>,
}

impl<'a> LiteralTokens<'a> {
    fn collect(context: &ProposalContext<'a>) -> Self {
        let variable_shapes = Self::variable_shapes(context);
        let mut literals = Self::default();
        for row in 0..context.rows() {
            for (index, analyzed) in context.open_tokens(row) {
                let token = &analyzed.token;
                let is_shape_value = variable_shapes.contains(&analyzed.anchored);
                if !token.has_letters() || token.is_number() || is_shape_value {
                    continue;
                }
                let folded = analyzed.folded.as_str();
                literals.spellings.add(folded, &token.text);
                if literals.rows.entry(folded).or_default().add_in_order(row) {
                    *literals.token_index_sums.entry(folded).or_default() += index as f64;
                }
            }
        }
        literals
    }

    fn variable_shapes(context: &ProposalContext<'a>) -> BTreeSet<&'a Shape> {
        let mut values_by_shape: BTreeMap<&Shape, DistinctValues> = BTreeMap::new();
        for row in 0..context.rows() {
            for (_, analyzed) in context.open_tokens(row) {
                if analyzed.anchored.contains_number() {
                    values_by_shape
                        .entry(&analyzed.anchored)
                        .or_default()
                        .add(&analyzed.folded);
                }
            }
        }
        values_by_shape
            .into_iter()
            .filter(|(_, values)| values.varies)
            .map(|(shape, _)| shape)
            .collect()
    }

    fn within_flag_bounds(&self, context: &ProposalContext) -> Vec<(&'a str, &RowSet)> {
        self.rows
            .iter()
            .filter(|(_, rows)| {
                let share = context.share(rows.len());
                context.settings.flag_min <= share && share <= context.settings.flag_max
            })
            .map(|(folded, rows)| (*folded, rows))
            .collect()
    }

    fn canonical(&self, folded: &str) -> String {
        self.spellings
            .canonical(folded)
            .unwrap_or_else(|| folded.to_string())
    }

    fn mean_token_index(&self, folded: &str) -> f64 {
        self.token_index_sums[folded] / self.rows[folded].len() as f64
    }
}

pub struct LiteralProposer;

impl LiteralProposer {
    const NAME: &'static str = "literal";
}

impl Proposer for LiteralProposer {
    fn propose(&self, context: &ProposalContext) -> Vec<Candidate> {
        let literals = context.literals();
        literals
            .within_flag_bounds(context)
            .into_iter()
            .map(|(folded, _)| {
                let spelling = literals.canonical(folded);
                Candidate {
                    kind: ProposalKind::Flag,
                    rule: RuleDefinition::pattern(RuleDefinition::literal_token_pattern(&spelling)),
                    proposer: Self::NAME,
                    suggested_name: Some(spelling.clone()),
                    display: spelling,
                }
            })
            .collect()
    }
}

struct AlternativeGroup<'a> {
    members: Vec<&'a str>,
    rows: RowSet,
}

pub struct CategoryProposer;

impl CategoryProposer {
    const NAME: &'static str = "category";
    const MAX_COOCCURRENCE_SHARE: f64 = 0.01;
    const MAX_TOKEN_INDEX_DISTANCE: f64 = 1.0;
    const MIN_GROUP_COVERAGE: f64 = 0.2;
    const MIN_MEMBERS: usize = 2;

    fn are_alternatives(literals: &LiteralTokens, first: &str, second: &str) -> bool {
        let first_rows = &literals.rows[first];
        let second_rows = &literals.rows[second];
        let together = first_rows.shared_with(second_rows);
        let either = first_rows.len() + second_rows.len() - together;
        let rarely_together = crate::share(together, either) < Self::MAX_COOCCURRENCE_SHARE;
        let index_distance =
            (literals.mean_token_index(first) - literals.mean_token_index(second)).abs();
        rarely_together && index_distance < Self::MAX_TOKEN_INDEX_DISTANCE
    }

    fn group<'a>(
        literals: &LiteralTokens<'a>,
        context: &ProposalContext,
    ) -> Vec<AlternativeGroup<'a>> {
        let mut eligible = literals.within_flag_bounds(context);
        eligible.sort_by(|first, second| {
            second
                .1
                .len()
                .cmp(&first.1.len())
                .then_with(|| first.0.cmp(second.0))
        });
        let mut groups: Vec<AlternativeGroup> = Vec::new();
        for (folded, rows) in eligible {
            let fitting = groups.iter_mut().find(|group| {
                group
                    .members
                    .iter()
                    .all(|member| Self::are_alternatives(literals, member, folded))
            });
            match fitting {
                Some(group) => {
                    group.members.push(folded);
                    group.rows = group.rows.union(rows);
                }
                None => groups.push(AlternativeGroup {
                    members: vec![folded],
                    rows: rows.clone(),
                }),
            }
        }
        groups
    }

    /// Drops values that are misspellings of a more frequent one; the step corrects them.
    fn without_misspellings(by_frequency: impl Iterator<Item = String>) -> Vec<String> {
        let mut values: Vec<String> = Vec::new();
        for value in by_frequency {
            if Speller::new(&values, &[]).correct(&value).is_none() {
                values.push(value);
            }
        }
        values
    }
}

impl Proposer for CategoryProposer {
    fn propose(&self, context: &ProposalContext) -> Vec<Candidate> {
        let literals = context.literals();
        Self::group(literals, context)
            .into_iter()
            .filter(|group| {
                group.members.len() >= Self::MIN_MEMBERS
                    && context.share(group.rows.len()) >= Self::MIN_GROUP_COVERAGE
            })
            .map(|group| {
                let values = Self::without_misspellings(
                    group
                        .members
                        .iter()
                        .map(|member| literals.canonical(member)),
                );
                Candidate {
                    kind: ProposalKind::Category,
                    display: values.join(VALUE_SEPARATOR),
                    rule: RuleDefinition::typo_tolerant_vocabulary(values),
                    proposer: Self::NAME,
                    suggested_name: None,
                }
            })
            .collect()
    }
}
