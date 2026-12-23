use crate::csv_source::{CsvSource, RaggedRows};
use crate::error::Result;
use crate::identity::StepId;
use crate::normalize::NormalizeOp;
use crate::preparation::PreparationRule;
use crate::profile::{
    Amount, AmountFilter, CharacterIssue, ColumnProfile, FrequentValues, PartKind, ProfileView,
    RowFilter, is_filled,
};
use crate::proposal::RowTally;
use crate::recipe::Recipe;
use crate::rule::RuleDefinition;
use crate::shape::Shape;
use crate::step::StepKind;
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
    SameAsOtherColumn,
    SpellingVariants,
    ExtraWhitespace,
    BracketedTail,
    Placeholders,
}

impl Rule {
    pub const ALL: [Self; 7] = [
        Self::RareShapes,
        Self::ZeroAmounts,
        Self::SameAsOtherColumn,
        Self::SpellingVariants,
        Self::ExtraWhitespace,
        Self::BracketedTail,
        Self::Placeholders,
    ];
    const MOST_ROWS: f64 = 0.5;
    const MIN_AGREEMENT: f64 = 0.5;
    const MIN_SAME_SHARE: f64 = 0.05;
    const MAX_LISTED_VALUES: usize = 50;
    const WORD_EDGE: &'static str = r"\b";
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
            Self::SameAsOtherColumn => "same_as_other_column",
            Self::SpellingVariants => "spelling_variants",
            Self::ExtraWhitespace => "extra_whitespace",
            Self::BracketedTail => "bracketed_tail",
            Self::Placeholders => "placeholders",
        }
    }

    /// The rule whose suggestion adds this preparation, so that an added one is found again.
    pub fn behind(op: &NormalizeOp) -> Option<Self> {
        match op {
            NormalizeOp::CollapseSpaces => Some(Self::ExtraWhitespace),
            NormalizeOp::Replace {
                from,
                to,
                whole_cell: true,
            } if to.is_empty() => {
                if FrequentValues::is_placeholder(from) {
                    Some(Self::Placeholders)
                } else if Amount::is_written_zero(from) {
                    Some(Self::ZeroAmounts)
                } else {
                    None
                }
            }
            NormalizeOp::RegexReplace {
                pattern,
                whole_cell: false,
                ..
            } if pattern.starts_with(Self::WORD_EDGE) && pattern.ends_with(Self::WORD_EDGE) => {
                Some(Self::SpellingVariants)
            }
            _ => None,
        }
    }

    /// The view that shows what the rule found.
    pub fn view(self) -> ProfileView {
        match self {
            Self::RareShapes => ProfileView::Shapes,
            Self::ZeroAmounts => ProfileView::Distribution,
            Self::SameAsOtherColumn | Self::BracketedTail => ProfileView::Parts,
            Self::SpellingVariants => ProfileView::Spellings,
            Self::ExtraWhitespace => ProfileView::Characters,
            Self::Placeholders => ProfileView::FrequentValues,
        }
    }

    pub fn find(self, profile: &ColumnProfile, context: &RowContext) -> Option<Suggestion> {
        let (finding, filter) = match self {
            Self::RareShapes => Self::rare_shapes(profile)?,
            Self::ZeroAmounts => Self::zero_amounts(profile)?,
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
        let values = profile.distinct_values(&zeros);
        Some((Finding::ZeroAmounts { values }, zeros))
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
        let listed = placeholders.iter().map(|count| count.value.clone());
        let filter = RowFilter::Values(listed.collect());
        let values = profile.distinct_values(&filter);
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

/// What a rule found, with what is needed to describe it and to act on it.
#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    RareShapes {
        shapes: Vec<Shape>,
        cluster: Option<Range<usize>>,
    },
    ZeroAmounts {
        values: Vec<String>,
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

/// What became of a suggestion: the analyst left the column as it is, or took the action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Leave,
    Change,
}

/// A finding offered to the analyst with what can be done about it; nothing is done before
/// they choose it.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub rule: Rule,
    pub finding: Finding,
    pub filter: RowFilter,
    pub rows: Vec<usize>,
    pub strength: f64,
    pub examples: Vec<String>,
}

impl Suggestion {
    const EXAMPLES: usize = 3;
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
        }
    }

    /// What a click on the suggestion adds, and to which step of the work. A change of the
    /// column's own cells is a preparation rule, so that it runs before everything else; what
    /// makes a new column, or only leaves text out of the leftover, is a rule of the recipe.
    pub fn action(&self, column: &str, suffixes: &ColumnSuffixes) -> SuggestedAction {
        match &self.finding {
            Finding::ExtraWhitespace => {
                SuggestedAction::prepare(column, [NormalizeOp::CollapseSpaces])
            }
            Finding::ZeroAmounts { values } | Finding::Placeholders { values } => {
                SuggestedAction::prepare(column, values.iter().map(|value| Self::emptied(value)))
            }
            Finding::SpellingVariants { aliases } => SuggestedAction::prepare(
                column,
                aliases
                    .iter()
                    .map(|(written, usual)| Self::respelled(written, usual)),
            ),
            Finding::RareShapes { shapes, .. } => SuggestedAction::AddStep(SuggestedStep {
                kind: StepKind::ExtractValue,
                pattern: Self::whole_value(shapes.iter().map(Shape::value_pattern)),
                column: format!("{column} {}", suffixes.note),
            }),
            Finding::BracketedTail => SuggestedAction::AddStep(SuggestedStep {
                kind: StepKind::ExtractValue,
                pattern: Self::BRACKETED_TAIL_PATTERN.to_string(),
                column: format!("{column} {}", suffixes.bracketed),
            }),
            Finding::SameAsOtherColumn { pattern, .. } => SuggestedAction::AddStep(SuggestedStep {
                kind: StepKind::Ignore,
                pattern: pattern.clone(),
                column: String::new(),
            }),
        }
    }

    fn emptied(value: &str) -> NormalizeOp {
        NormalizeOp::Replace {
            from: value.to_string(),
            to: String::new(),
            whole_cell: true,
        }
    }

    fn respelled(written: &str, usual: &str) -> NormalizeOp {
        NormalizeOp::RegexReplace {
            pattern: format!(
                "{edge}{}{edge}",
                regex::escape(written),
                edge = Rule::WORD_EDGE
            ),
            with: usual.replace('$', "$$"),
            whole_cell: false,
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

/// What a suggestion adds when it is taken.
#[derive(Debug, Clone, PartialEq)]
pub enum SuggestedAction {
    /// Rules of the reading, which change the column's cells before it is split.
    Prepare(Vec<PreparationRule>),
    /// A rule of the column's recipe.
    AddStep(SuggestedStep),
}

impl SuggestedAction {
    fn prepare(column: &str, ops: impl IntoIterator<Item = NormalizeOp>) -> Self {
        Self::Prepare(
            ops.into_iter()
                .map(|op| PreparationRule::for_column(op, column))
                .collect(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuggestedStep {
    pub kind: StepKind,
    pub pattern: String,
    /// The new column's name; empty for a rule that only leaves text out.
    pub column: String,
}

impl SuggestedStep {
    /// The step of the recipe that does what this one suggests, once it was added.
    pub fn added_to<'a>(&self, recipe: &'a Recipe) -> Option<&'a StepId> {
        recipe
            .ordered_steps()
            .find(|(_, step)| {
                step.kind() == self.kind
                    && step.rule().pattern.as_deref() == Some(self.pattern.as_str())
            })
            .map(|(id, _)| id)
    }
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

    pub fn shown(&self) -> &[Suggestion] {
        &self.all[..self.all.len().min(Self::SHOWN)]
    }

    pub fn hidden(&self) -> usize {
        self.all.len() - self.shown().len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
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

impl ColumnCheck {
    /// Whether there is something to look at before the column is kept as it is.
    pub fn needs_a_look(&self) -> bool {
        !self.suggestions.is_empty() || self.profile.packed_part().is_some()
    }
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
