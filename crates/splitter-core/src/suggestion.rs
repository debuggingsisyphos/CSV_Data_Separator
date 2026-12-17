use crate::csv_source::{CsvSource, RaggedRows};
use crate::error::Result;
use crate::normalize::NormalizeOp;
use crate::preparation::PreparationRule;
use crate::profile::{
    AmountFilter, CharacterIssue, ColumnProfile, FrequentValues, PartKind, ProfileView, RowFilter,
    is_filled,
};
use crate::proposal::{Candidate, RowTally};
use crate::rule::RuleDefinition;
use crate::shape::Shape;
use crate::step::ProposalKind;
use crate::text::Tokenizer;
use serde::Serialize;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

/// A generic rule that looks at a column profile for one structural fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    RareShapes,
    ZeroAmounts,
    PackedParts,
    SameAsOtherColumn,
    SpellingVariants,
    ExtraWhitespace,
    BracketedTail,
    Placeholders,
}

impl Rule {
    pub const ALL: [Self; 8] = [
        Self::RareShapes,
        Self::ZeroAmounts,
        Self::PackedParts,
        Self::SameAsOtherColumn,
        Self::SpellingVariants,
        Self::ExtraWhitespace,
        Self::BracketedTail,
        Self::Placeholders,
    ];
    const MOST_ROWS: f64 = 0.5;
    const MIN_PACKED_PARTS: usize = 2;
    const MIN_AGREEMENT: f64 = 0.5;
    const MIN_SAME_SHARE: f64 = 0.05;
    const MAX_LISTED_VALUES: usize = 50;
    const WHITESPACE_ISSUES: [CharacterIssue; 4] = [
        CharacterIssue::LeadingSpace,
        CharacterIssue::TrailingSpace,
        CharacterIssue::DoubleSpace,
        CharacterIssue::NoBreakSpace,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::RareShapes => "rare_shapes",
            Self::ZeroAmounts => "zero_amounts",
            Self::PackedParts => "packed_parts",
            Self::SameAsOtherColumn => "same_as_other_column",
            Self::SpellingVariants => "spelling_variants",
            Self::ExtraWhitespace => "extra_whitespace",
            Self::BracketedTail => "bracketed_tail",
            Self::Placeholders => "placeholders",
        }
    }

    /// The view that shows what the rule found.
    pub fn view(self) -> ProfileView {
        match self {
            Self::RareShapes => ProfileView::Shapes,
            Self::ZeroAmounts => ProfileView::Distribution,
            Self::PackedParts | Self::SameAsOtherColumn | Self::BracketedTail => ProfileView::Parts,
            Self::SpellingVariants => ProfileView::Spellings,
            Self::ExtraWhitespace => ProfileView::Characters,
            Self::Placeholders => ProfileView::FrequentValues,
        }
    }

    /// The answer the rule sets before the analyst decides.
    fn proposed_answer(self) -> Answer {
        match self {
            Self::ZeroAmounts | Self::BracketedTail | Self::ExtraWhitespace => Answer::Leave,
            _ => Answer::Change,
        }
    }

    pub fn find(self, profile: &ColumnProfile, context: &RowContext) -> Option<Suggestion> {
        let (finding, filter) = match self {
            Self::RareShapes => Self::rare_shapes(profile)?,
            Self::ZeroAmounts => Self::zero_amounts(profile)?,
            Self::PackedParts => Self::packed_parts(profile)?,
            Self::SameAsOtherColumn => Self::same_as_other_column(profile, context)?,
            Self::SpellingVariants => Self::spelling_variants(profile)?,
            Self::ExtraWhitespace => Self::extra_whitespace(profile)?,
            Self::BracketedTail => Self::bracketed_tail(),
            Self::Placeholders => Self::placeholders(profile)?,
        };
        let rows = profile.rows_matching(&filter);
        (!rows.is_empty()).then(|| Suggestion::new(self, finding, filter, rows, profile))
    }

    fn rare_shapes(profile: &ColumnProfile) -> Option<(Finding, RowFilter)> {
        let rare: Vec<Shape> = profile
            .shapes()
            .rare()
            .filter(|count| !FrequentValues::is_placeholder(&profile.values()[count.example_row()]))
            .map(|count| count.shape.clone())
            .collect();
        let filter = RowFilter::Shapes(rare.clone());
        let cluster = profile.positions().cluster();
        (!rare.is_empty()).then_some((
            Finding::RareShapes {
                shapes: rare,
                cluster,
            },
            filter,
        ))
    }

    fn zero_amounts(profile: &ColumnProfile) -> Option<(Finding, RowFilter)> {
        let amounts = profile
            .amounts()
            .filter(|amounts| amounts.zero_rows() > 0)?;
        let zeros = RowFilter::Amount {
            mark: amounts.mark(),
            filter: AmountFilter::zero(),
        };
        Some((Finding::ZeroAmounts, zeros))
    }

    fn packed_parts(profile: &ColumnProfile) -> Option<(Finding, RowFilter)> {
        let parts = profile.parts();
        let is_compound =
            profile.amounts().is_none() && parts.parts_per_value() >= Self::MIN_PACKED_PARTS as f64;
        let kind = parts
            .counts()
            .iter()
            .filter(|count| !matches!(count.kind, PartKind::Word | PartKind::Symbols))
            .find(|count| parts.share(count) > Self::MOST_ROWS)?
            .kind;
        is_compound.then_some((Finding::PackedParts { kind }, RowFilter::Part(kind)))
    }

    fn same_as_other_column(
        profile: &ColumnProfile,
        context: &RowContext,
    ) -> Option<(Finding, RowFilter)> {
        let tokenizer = Tokenizer::default();
        let tokens: Vec<Vec<String>> = profile
            .values()
            .iter()
            .map(|value| {
                tokenizer
                    .tokenize(value)
                    .into_iter()
                    .map(|token| token.text)
                    .collect()
            })
            .collect();
        let best = context
            .columns
            .iter()
            .filter_map(|other| SameValues::find(other, profile, &tokens))
            .max_by_key(|same| same.rows.len())?;
        let pattern = best.pattern();
        let kind = best.kind();
        Some((
            Finding::SameAsOtherColumn {
                other: best.column,
                kind,
                pattern,
            },
            RowFilter::Rows(best.rows),
        ))
    }

    fn spelling_variants(profile: &ColumnProfile) -> Option<(Finding, RowFilter)> {
        let aliases: BTreeMap<String, String> = profile
            .spellings()
            .groups()
            .iter()
            .flat_map(|group| {
                group
                    .variants
                    .iter()
                    .map(|variant| (variant.spelling.clone(), group.usual.clone()))
            })
            .collect();
        let written: Vec<String> = aliases.keys().cloned().collect();
        (!aliases.is_empty()).then_some((
            Finding::SpellingVariants { aliases },
            RowFilter::Spellings(written),
        ))
    }

    fn extra_whitespace(profile: &ColumnProfile) -> Option<(Finding, RowFilter)> {
        let issues: Vec<CharacterIssue> = Self::WHITESPACE_ISSUES
            .into_iter()
            .filter(|&issue| profile.characters().rows_with(issue) > 0)
            .collect();
        (!issues.is_empty()).then_some((Finding::ExtraWhitespace, RowFilter::Characters(issues)))
    }

    fn bracketed_tail() -> (Finding, RowFilter) {
        (Finding::BracketedTail, RowFilter::BracketedTail)
    }

    fn placeholders(profile: &ColumnProfile) -> Option<(Finding, RowFilter)> {
        let placeholders = profile.frequent().placeholders();
        let placeholder_rows: usize = placeholders.iter().map(|count| count.rows).sum();
        let is_otherwise_typed =
            crate::share(placeholder_rows, profile.filled_rows()) < Self::MOST_ROWS;
        let values: Vec<String> = placeholders
            .iter()
            .map(|count| count.value.clone())
            .collect();
        let filter = RowFilter::Values(values.clone());
        (is_otherwise_typed && !values.is_empty())
            .then_some((Finding::Placeholders { values }, filter))
    }
}

/// Rows where a token of the column equals the value of another column in the same row.
struct SameValues {
    column: String,
    rows: Vec<usize>,
    texts: RowTally,
}

impl SameValues {
    fn find(other: &OtherColumn, profile: &ColumnProfile, tokens: &[Vec<String>]) -> Option<Self> {
        if other.values.len() != tokens.len() {
            return None;
        }
        let mut same = Self {
            column: other.name.clone(),
            rows: Vec::new(),
            texts: RowTally::default(),
        };
        let mut compared = 0;
        for (row, (other_value, tokens)) in other.values.iter().zip(tokens).enumerate() {
            let other_value = other_value.trim();
            if other_value.is_empty() || !is_filled(&profile.values()[row]) {
                continue;
            }
            compared += 1;
            if tokens.iter().any(|token| token == other_value) {
                same.rows.push(row);
                same.texts.count(other_value);
            }
        }
        let agrees = crate::share(same.rows.len(), compared) >= Rule::MIN_AGREEMENT;
        let is_frequent =
            crate::share(same.rows.len(), profile.filled_rows()) >= Rule::MIN_SAME_SHARE;
        (agrees && is_frequent).then_some(same)
    }

    fn kind(&self) -> PartKind {
        let mut kinds: BTreeMap<PartKind, usize> = BTreeMap::new();
        for (text, rows) in self.texts.counts() {
            *kinds.entry(PartKind::of_text(text)).or_default() += rows;
        }
        kinds
            .into_iter()
            .max_by_key(|&(_, rows)| rows)
            .map_or(PartKind::Word, |(kind, _)| kind)
    }

    /// The listed values when there are few, otherwise any text of their kind or shape.
    fn pattern(&self) -> String {
        if self.texts.distinct() <= Rule::MAX_LISTED_VALUES {
            let listed: Vec<String> = self
                .texts
                .counts()
                .map(|(text, _)| regex::escape(text))
                .collect();
            return RuleDefinition::token_pattern(&format!("(?:{})", listed.join("|")));
        }
        match self.kind() {
            PartKind::Number { digits } => {
                RuleDefinition::token_pattern(&format!(r"\d{{{digits}}}"))
            }
            _ => {
                let (example, _) = self.texts.counts().next().unwrap_or_default();
                RuleDefinition::token_pattern(&Shape::generic(example).value_pattern())
            }
        }
    }
}

/// What a rule found, with what is needed to describe it and to prepare the change.
#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    RareShapes {
        shapes: Vec<Shape>,
        cluster: Option<Range<usize>>,
    },
    ZeroAmounts,
    PackedParts {
        kind: PartKind,
    },
    SameAsOtherColumn {
        other: String,
        kind: PartKind,
        pattern: String,
    },
    SpellingVariants {
        aliases: BTreeMap<String, String>,
    },
    ExtraWhitespace,
    BracketedTail,
    Placeholders {
        values: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Leave,
    Change,
}

/// A finding offered to the analyst with an answer already set.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub rule: Rule,
    pub finding: Finding,
    pub filter: RowFilter,
    pub rows: Vec<usize>,
    pub strength: f64,
    pub examples: Vec<String>,
    pub answer: Answer,
}

impl Suggestion {
    const EXAMPLES: usize = 3;
    const EXAMPLE_SEPARATOR: &str = " | ";
    const SAMPLE_ROWS: usize = 50;
    const ZERO_AMOUNT_PATTERN: &str = r"^\s*\p{Sc}?\s*[-+]?0+(?:[.,]0+)?\s*\p{Sc}?\s*$";
    const BRACKETED_TAIL_PATTERN: &str = r"[(\[]([^()\[\]]*)[)\]]\s*$";
    const WHOLE_VALUE: (&str, &str) = (r"^\s*(", r")\s*$");

    fn new(
        rule: Rule,
        finding: Finding,
        filter: RowFilter,
        rows: Vec<usize>,
        profile: &ColumnProfile,
    ) -> Self {
        let mut examples: Vec<String> = Vec::new();
        for &row in &rows {
            let value = &profile.values()[row];
            if !examples.contains(value) {
                examples.push(value.clone());
            }
            if examples.len() == Self::EXAMPLES {
                break;
            }
        }
        Self {
            rule,
            strength: crate::share(rows.len(), profile.filled_rows()).min(1.0),
            finding,
            filter,
            rows,
            examples,
            answer: rule.proposed_answer(),
        }
    }

    /// Whether the analyst left the answer the rule set.
    pub fn keeps_proposed_answer(&self) -> bool {
        self.answer == self.rule.proposed_answer()
    }

    /// The preparation rule that settles the finding for the column, where the reading is the
    /// place to change its cells: they are then clean in the output too, kept or split.
    pub fn preparation_rule(&self, column: &str) -> Option<PreparationRule> {
        match self.finding {
            Finding::ExtraWhitespace => Some(PreparationRule::for_column(
                NormalizeOp::CollapseSpaces,
                column,
            )),
            _ => None,
        }
    }

    /// What a Change answer becomes in the review of the column's values.
    pub fn prepared_step(&self, column: &str, suffixes: &ColumnSuffixes) -> Option<PreparedStep> {
        if self.answer == Answer::Leave {
            return None;
        }
        let change = match &self.finding {
            Finding::ExtraWhitespace => return None,
            Finding::RareShapes { shapes, .. } => PreparedChange::Extract {
                pattern: Self::whole_value(shapes.iter().map(Shape::value_pattern)),
                column: format!("{column} {}", suffixes.note),
            },
            Finding::ZeroAmounts => PreparedChange::Ignore {
                pattern: Self::ZERO_AMOUNT_PATTERN.to_string(),
            },
            Finding::PackedParts { kind } => PreparedChange::PreferParts(*kind),
            Finding::SameAsOtherColumn { pattern, .. } => PreparedChange::Ignore {
                pattern: pattern.clone(),
            },
            Finding::SpellingVariants { aliases } => PreparedChange::Unify(aliases.clone()),
            Finding::BracketedTail => PreparedChange::Extract {
                pattern: Self::BRACKETED_TAIL_PATTERN.to_string(),
                column: format!("{column} {}", suffixes.bracketed),
            },
            Finding::Placeholders { values } => PreparedChange::Ignore {
                pattern: Self::whole_value(values.iter().map(|value| regex::escape(value.trim()))),
            },
        };
        Some(PreparedStep {
            rule: self.rule,
            display: self.taken_text(&change),
            change,
            rows: self.rows.iter().copied().take(Self::SAMPLE_ROWS).collect(),
        })
    }

    /// The text the change's pattern takes from the examples, so that the review names what a
    /// step removes or extracts rather than whole values.
    fn taken_text(&self, change: &PreparedChange) -> String {
        let whole_examples = self.examples.join(Self::EXAMPLE_SEPARATOR);
        let (PreparedChange::Extract { pattern, .. } | PreparedChange::Ignore { pattern }) = change
        else {
            return whole_examples;
        };
        let Ok(regex) = regex::Regex::new(pattern) else {
            return whole_examples;
        };
        let mut taken: Vec<&str> = Vec::new();
        for found in self
            .examples
            .iter()
            .filter_map(|example| regex.find(example))
        {
            let text = found.as_str().trim();
            if !taken.contains(&text) {
                taken.push(text);
            }
        }
        if taken.is_empty() {
            whole_examples
        } else {
            taken.join(Self::EXAMPLE_SEPARATOR)
        }
    }

    fn whole_value(alternatives: impl Iterator<Item = String>) -> String {
        let alternatives: Vec<String> = alternatives.collect();
        let (start, end) = Self::WHOLE_VALUE;
        format!("{start}(?:{}){end}", alternatives.join("|"))
    }
}

/// The words appended to the column's name for new columns a suggestion makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnSuffixes {
    pub note: String,
    pub bracketed: String,
}

impl Default for ColumnSuffixes {
    fn default() -> Self {
        Self {
            note: "Note".to_string(),
            bracketed: "Brackets".to_string(),
        }
    }
}

/// A change chosen in the column check, waiting in the review of the column's values.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedStep {
    pub rule: Rule,
    pub display: String,
    pub change: PreparedChange,
    /// Rows the change is about, so that the review's sample contains them.
    pub rows: Vec<usize>,
}

impl PreparedStep {
    /// The proposal the step becomes in the review, for the changes that make a step.
    pub fn candidate(&self) -> Option<Candidate> {
        let (pattern, suggested_name) = match &self.change {
            PreparedChange::Extract { pattern, column } => (pattern, Some(column.clone())),
            PreparedChange::Ignore { pattern } => (pattern, None),
            _ => return None,
        };
        Some(Candidate {
            kind: ProposalKind::Value,
            rule: RuleDefinition::pattern(pattern.clone()),
            proposer: self.rule.name(),
            display: self.display.clone(),
            suggested_name,
        })
    }

    /// Whether the review should offer to ignore the matched text rather than keep it.
    pub fn ignores(&self) -> bool {
        matches!(self.change, PreparedChange::Ignore { .. })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PreparedChange {
    Extract { pattern: String, column: String },
    Ignore { pattern: String },
    PreferParts(PartKind),
    Unify(BTreeMap<String, String>),
}

/// Every rule's suggestion for a column, strongest first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Suggestions {
    all: Vec<Suggestion>,
}

impl Suggestions {
    pub const SHOWN: usize = 6;

    pub fn for_column(profile: &ColumnProfile, context: &RowContext) -> Self {
        let mut all: Vec<Suggestion> = Rule::ALL
            .into_iter()
            .filter_map(|rule| rule.find(profile, context))
            .collect();
        all.sort_by(|first, second| second.strength.total_cmp(&first.strength));
        Self { all }
    }

    pub fn all(&self) -> &[Suggestion] {
        &self.all
    }

    pub fn all_mut(&mut self) -> &mut [Suggestion] {
        &mut self.all
    }

    pub fn shown(&self) -> &[Suggestion] {
        &self.all[..self.all.len().min(Self::SHOWN)]
    }

    pub fn hidden(&self) -> usize {
        self.all.len() - self.shown().len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn has_changes(&self) -> bool {
        self.all
            .iter()
            .any(|suggestion| suggestion.answer == Answer::Change)
    }

    pub fn prepared_steps(&self, column: &str, suffixes: &ColumnSuffixes) -> Vec<PreparedStep> {
        self.all
            .iter()
            .filter_map(|suggestion| suggestion.prepared_step(column, suffixes))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
struct OtherColumn {
    name: String,
    values: Arc<Vec<String>>,
}

/// The other columns' values of the same rows, for facts across columns.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowContext {
    columns: Vec<OtherColumn>,
}

impl RowContext {
    pub fn new(columns: impl IntoIterator<Item = (String, Vec<String>)>) -> Self {
        Self {
            columns: columns
                .into_iter()
                .map(|(name, values)| OtherColumn {
                    name,
                    values: Arc::new(values),
                })
                .collect(),
        }
    }

    pub fn of_source(source: &CsvSource, column: &str) -> Result<Self> {
        Ok(FileColumns::read(source)?.context_of(column))
    }
}

/// A column's profile with what the rules suggest for it.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnCheck {
    pub profile: ColumnProfile,
    pub suggestions: Suggestions,
}

/// Every column of a file, read once, so that each can be checked against the others.
#[derive(Debug, Clone)]
pub struct FileColumns {
    columns: Vec<OtherColumn>,
    delimiter: char,
    ragged: RaggedRows,
}

impl FileColumns {
    pub fn read(source: &CsvSource) -> Result<Self> {
        let headers = source.headers();
        let mut values: Vec<Vec<String>> = vec![Vec::new(); headers.len()];
        let mut ragged = RaggedRows::default();
        for record in source.source_records() {
            let record = record?;
            ragged.note(&record, None);
            for (index, field) in record.fields.into_iter().enumerate() {
                values[index].push(field);
            }
        }
        Ok(Self {
            columns: headers
                .iter()
                .cloned()
                .zip(values)
                .map(|(name, values)| OtherColumn {
                    name,
                    values: Arc::new(values),
                })
                .collect(),
            delimiter: char::from(source.dialect().delimiter),
            ragged,
        })
    }

    /// The rows whose field count differs from the header's.
    pub fn ragged_rows(&self) -> &RaggedRows {
        &self.ragged
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.columns.iter().map(|column| column.name.as_str())
    }

    pub fn values(&self, column: &str) -> Option<&[String]> {
        self.columns
            .iter()
            .find(|known| known.name == column)
            .map(|known| known.values.as_slice())
    }

    pub fn context_of(&self, column: &str) -> RowContext {
        RowContext {
            columns: self
                .columns
                .iter()
                .filter(|other| other.name != column)
                .cloned()
                .collect(),
        }
    }

    pub fn check(&self, column: &str) -> Option<ColumnCheck> {
        let values = self.values(column)?.to_vec();
        let profile = ColumnProfile::of(column, values, self.delimiter);
        let suggestions = Suggestions::for_column(&profile, &self.context_of(column));
        Some(ColumnCheck {
            profile,
            suggestions,
        })
    }
}

/// The prepared steps as the proposal engine uses them: pinned proposals first, then proposals
/// of preferred part kinds, and confirmed spellings added to category proposals.
#[derive(Debug, Clone, Default)]
pub struct PreparedProposals {
    pinned: Vec<Candidate>,
    preferred_parts: Vec<PartKind>,
    aliases: BTreeMap<String, String>,
}

impl PreparedProposals {
    pub fn of(steps: &[PreparedStep]) -> Self {
        let mut prepared = Self {
            pinned: steps.iter().filter_map(PreparedStep::candidate).collect(),
            ..Self::default()
        };
        for step in steps {
            match &step.change {
                PreparedChange::PreferParts(kind) => prepared.preferred_parts.push(*kind),
                PreparedChange::Unify(aliases) => prepared.aliases.extend(aliases.clone()),
                _ => {}
            }
        }
        prepared
    }

    pub fn pinned(&self) -> &[Candidate] {
        &self.pinned
    }

    pub fn prefers(&self, kind: Option<PartKind>) -> bool {
        kind.is_some_and(|kind| self.preferred_parts.contains(&kind))
    }

    /// A category proposal also takes the confirmed spellings of its values.
    pub fn with_aliases(&self, mut candidate: Candidate) -> Candidate {
        if let Some(values) = &candidate.rule.values {
            let confirmed = self
                .aliases
                .iter()
                .filter(|(_, usual)| values.contains(usual))
                .map(|(written, usual)| (written.clone(), usual.clone()));
            candidate.rule.aliases.extend(confirmed);
        }
        candidate
    }
}
