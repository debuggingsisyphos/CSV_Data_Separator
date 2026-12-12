use crate::project::ProposalSettings;
use crate::proposal::{AnalyzedSample, Candidate};
use crate::rule::RuleDefinition;
use crate::shape::{Shape, ShapeElement, Spellings};
use crate::step::ProposalKind;
use crate::text::{Span, SpanRelations, Token};
use std::collections::{BTreeMap, BTreeSet};

const VALUE_SEPARATOR: &str = " | ";
const CONTEXT_GAP_PATTERN: &str = r"\s+";

pub trait Proposer: Send + Sync {
    fn name(&self) -> &'static str;
    fn propose(&self, context: &ProposalContext) -> Vec<Candidate>;
}

pub struct ProposalContext<'a> {
    sample: &'a AnalyzedSample,
    covered: &'a [Vec<Span>],
    settings: &'a ProposalSettings,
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
        }
    }

    pub fn rows(&self) -> usize {
        self.sample.len()
    }

    pub fn share(&self, rows: usize) -> f64 {
        crate::share(rows, self.rows())
    }

    pub fn open_tokens(&self, row: usize) -> impl Iterator<Item = (usize, &'a Token)> + '_ {
        self.sample
            .tokens(row)
            .iter()
            .enumerate()
            .filter(move |(_, token)| !token.span.lies_within_any(&self.covered[row]))
    }

    fn anchor_word(&self, token: Option<&Token>) -> Option<String> {
        let token = token.filter(|token| token.is_word())?;
        self.sample.anchors().canonical(&token.text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Neighbor {
    Preceding(String),
    Following(String),
}

#[derive(Default)]
struct ShapeGroup {
    occurrences_per_row: BTreeMap<usize, usize>,
    values: BTreeSet<String>,
    neighbors: BTreeMap<Neighbor, BTreeSet<usize>>,
}

impl ShapeGroup {
    fn rows(&self) -> usize {
        self.occurrences_per_row.len()
    }

    fn uniqueness(&self) -> f64 {
        let single = self
            .occurrences_per_row
            .values()
            .filter(|&&count| count == 1)
            .count();
        crate::share(single, self.rows())
    }
}

pub struct ShapeProposer;

impl ShapeProposer {
    const NAME: &'static str = "shape";
    const MIN_UNIQUENESS_BEFORE_REFINING: f64 = 0.8;

    fn collect_groups(context: &ProposalContext) -> BTreeMap<Shape, ShapeGroup> {
        let anchors = context.sample.anchors();
        let mut groups: BTreeMap<Shape, ShapeGroup> = BTreeMap::new();
        for row in 0..context.rows() {
            let tokens = context.sample.tokens(row);
            for (index, token) in context.open_tokens(row) {
                let generic = Shape::generic(&token.text);
                if !generic.contains_number() {
                    continue;
                }
                let anchored = Shape::anchored(&token.text, anchors);
                let shapes: BTreeSet<Shape> = [generic, anchored].into_iter().collect();
                let preceding = context.anchor_word(
                    index
                        .checked_sub(1)
                        .and_then(|previous| tokens.get(previous)),
                );
                let following = context.anchor_word(tokens.get(index + 1));
                for shape in shapes {
                    let group = groups.entry(shape).or_default();
                    *group.occurrences_per_row.entry(row).or_default() += 1;
                    group.values.insert(token.folded());
                    for neighbor in [
                        preceding.clone().map(Neighbor::Preceding),
                        following.clone().map(Neighbor::Following),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        group.neighbors.entry(neighbor).or_default().insert(row);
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
        }
    }

    fn refined_candidate(shape: &Shape, neighbor: &Neighbor) -> Candidate {
        let body = shape.regex_body();
        let (pattern, display) = match neighbor {
            Neighbor::Preceding(word) => (
                format!("{}{CONTEXT_GAP_PATTERN}{body}", regex::escape(word)),
                format!("{word} + {}", shape.display()),
            ),
            Neighbor::Following(word) => (
                format!("{body}{CONTEXT_GAP_PATTERN}{}", regex::escape(word)),
                format!("{} + {word}", shape.display()),
            ),
        };
        Candidate {
            kind: ProposalKind::Value,
            rule: RuleDefinition::pattern(RuleDefinition::token_pattern(&pattern)),
            proposer: Self::NAME,
            display,
        }
    }
}

impl Proposer for ShapeProposer {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn propose(&self, context: &ProposalContext) -> Vec<Candidate> {
        let min_support = context.sample.min_support();
        let groups = Self::collect_groups(context);
        let supported: BTreeMap<&Shape, &ShapeGroup> = groups
            .iter()
            .filter(|(_, group)| group.rows() >= min_support)
            .collect();
        let mut candidates = Vec::new();
        for (shape, group) in &supported {
            if group.values.len() > 1 {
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
struct LiteralTokens {
    rows: BTreeMap<String, BTreeSet<usize>>,
    token_index_sums: BTreeMap<String, f64>,
    spellings: Spellings,
}

impl LiteralTokens {
    fn collect(context: &ProposalContext) -> Self {
        let variable_shapes = Self::variable_shapes(context);
        let mut literals = Self::default();
        for row in 0..context.rows() {
            for (index, token) in context.open_tokens(row) {
                let is_shape_value = variable_shapes
                    .contains(&Shape::anchored(&token.text, context.sample.anchors()));
                if !token.has_letters() || token.is_number() || is_shape_value {
                    continue;
                }
                let folded = token.folded();
                literals.spellings.add(&token.text);
                if literals.rows.entry(folded.clone()).or_default().insert(row) {
                    *literals.token_index_sums.entry(folded).or_default() += index as f64;
                }
            }
        }
        literals
    }

    fn variable_shapes(context: &ProposalContext) -> BTreeSet<Shape> {
        let mut values_by_shape: BTreeMap<Shape, BTreeSet<String>> = BTreeMap::new();
        for row in 0..context.rows() {
            for (_, token) in context.open_tokens(row) {
                let shape = Shape::anchored(&token.text, context.sample.anchors());
                if shape.contains_number() {
                    values_by_shape
                        .entry(shape)
                        .or_default()
                        .insert(token.folded());
                }
            }
        }
        values_by_shape
            .into_iter()
            .filter(|(_, values)| values.len() > 1)
            .map(|(shape, _)| shape)
            .collect()
    }

    fn within_flag_bounds(&self, context: &ProposalContext) -> Vec<(&String, &BTreeSet<usize>)> {
        self.rows
            .iter()
            .filter(|(_, rows)| {
                let share = context.share(rows.len());
                context.settings.flag_min <= share && share <= context.settings.flag_max
            })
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
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn propose(&self, context: &ProposalContext) -> Vec<Candidate> {
        let literals = LiteralTokens::collect(context);
        literals
            .within_flag_bounds(context)
            .into_iter()
            .map(|(folded, _)| {
                let spelling = literals.canonical(folded);
                Candidate {
                    kind: ProposalKind::Flag,
                    rule: RuleDefinition::pattern(RuleDefinition::literal_token_pattern(&spelling)),
                    proposer: Self::NAME,
                    display: spelling,
                }
            })
            .collect()
    }
}

struct AlternativeGroup<'a> {
    members: Vec<&'a String>,
    rows: BTreeSet<usize>,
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
        let together = first_rows.intersection(second_rows).count();
        let either = first_rows.union(second_rows).count();
        let rarely_together = crate::share(together, either) < Self::MAX_COOCCURRENCE_SHARE;
        let index_distance =
            (literals.mean_token_index(first) - literals.mean_token_index(second)).abs();
        rarely_together && index_distance < Self::MAX_TOKEN_INDEX_DISTANCE
    }

    fn group<'a>(
        literals: &'a LiteralTokens,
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
                    group.rows.extend(rows);
                }
                None => groups.push(AlternativeGroup {
                    members: vec![folded],
                    rows: rows.clone(),
                }),
            }
        }
        groups
    }
}

impl Proposer for CategoryProposer {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn propose(&self, context: &ProposalContext) -> Vec<Candidate> {
        let literals = LiteralTokens::collect(context);
        Self::group(&literals, context)
            .into_iter()
            .filter(|group| {
                group.members.len() >= Self::MIN_MEMBERS
                    && context.share(group.rows.len()) >= Self::MIN_GROUP_COVERAGE
            })
            .map(|group| {
                let values: Vec<String> = group
                    .members
                    .iter()
                    .map(|member| literals.canonical(member))
                    .collect();
                Candidate {
                    kind: ProposalKind::Category,
                    display: values.join(VALUE_SEPARATOR),
                    rule: RuleDefinition::vocabulary(values),
                    proposer: Self::NAME,
                }
            })
            .collect()
    }
}
