mod distribution;
mod parts;
mod shapes;
mod writing;

pub use distribution::{
    Amount, AmountBin, AmountFilter, AmountRange, AmountSummary, DecimalMark, LengthBin,
    LengthTally, Quartiles,
};
pub use parts::{Part, PartCount, PartKind, PartTally};
pub use shapes::{FrequentValues, PositionBlock, PositionStrip, ShapeCount, ShapeTally};
pub use writing::{
    CharacterChecks, CharacterIssue, SpellingGroup, SpellingGroups, SpellingVariant,
};

use crate::shape::Shape;
use crate::text::Span;
use std::collections::BTreeSet;
use std::ops::{Range, RangeInclusive};

pub(crate) fn is_filled(value: &str) -> bool {
    !value.trim().is_empty()
}

/// One way of looking at a column's profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProfileView {
    Shapes,
    Distribution,
    Positions,
    FrequentValues,
    Characters,
    Parts,
    Spellings,
    Lengths,
}

impl ProfileView {
    pub const ALL: [Self; 8] = [
        Self::Shapes,
        Self::Distribution,
        Self::Positions,
        Self::FrequentValues,
        Self::Characters,
        Self::Parts,
        Self::Spellings,
        Self::Lengths,
    ];
}

/// Which rows of a column a click on a view stands for.
#[derive(Debug, Clone, PartialEq)]
pub enum RowFilter {
    Shapes(Vec<Shape>),
    Part(PartKind),
    BracketedTail,
    Values(Vec<String>),
    Block(Range<usize>),
    Rows(Vec<usize>),
    Amount {
        mark: DecimalMark,
        filter: AmountFilter,
    },
    Length(RangeInclusive<usize>),
    Spellings(Vec<String>),
    Characters(Vec<CharacterIssue>),
}

impl RowFilter {
    pub fn matches(&self, row: usize, value: &str) -> bool {
        match self {
            Self::Values(wanted) => wanted.iter().any(|wanted| wanted == value),
            Self::Block(rows) => rows.contains(&row),
            Self::Rows(sorted_rows) => sorted_rows.binary_search(&row).is_ok(),
            _ if !is_filled(value) => false,
            Self::Shapes(shapes) => shapes.contains(&Shape::generic(value)),
            Self::Amount { mark, filter } => filter.admits(Amount::read(value, *mark)),
            Self::Length(lengths) => lengths.contains(&value.chars().count()),
            Self::Part(_) | Self::BracketedTail | Self::Spellings(_) | Self::Characters(_) => {
                !self.marks(value).is_empty()
            }
        }
    }

    /// The parts of a value that make it match, for highlighting; empty when the filter is
    /// about the whole value.
    pub fn marks(&self, value: &str) -> Vec<Span> {
        match self {
            Self::Part(kind) => Part::scan(value)
                .into_iter()
                .filter(|part| part.kind == *kind)
                .map(|part| part.span)
                .collect(),
            Self::BracketedTail => {
                let end = value.trim_end().len();
                Part::scan(value)
                    .into_iter()
                    .filter(|part| part.kind == PartKind::Bracketed && part.span.end == end)
                    .map(|part| part.span)
                    .collect()
            }
            Self::Spellings(spellings) => SpellingGroups::words(value)
                .filter(|(_, word)| spellings.iter().any(|spelling| spelling == word))
                .map(|(start, word)| start..start + word.len())
                .collect(),
            Self::Characters(issues) => {
                let mut spans: Vec<Span> =
                    issues.iter().flat_map(|issue| issue.spans(value)).collect();
                spans.sort_by_key(|span| span.start);
                spans
            }
            Self::Shapes(_)
            | Self::Values(_)
            | Self::Block(_)
            | Self::Rows(_)
            | Self::Amount { .. }
            | Self::Length(_) => Vec::new(),
        }
    }
}

/// Everything the program can tell about one column without knowing what it means: built once
/// over every row.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnProfile {
    column: String,
    values: Vec<String>,
    filled_rows: usize,
    shapes: ShapeTally,
    parts: PartTally,
    amounts: Option<AmountSummary>,
    positions: PositionStrip,
    characters: CharacterChecks,
    spellings: SpellingGroups,
    lengths: LengthTally,
    frequent: FrequentValues,
}

impl ColumnProfile {
    const MOST_ROWS: f64 = 0.5;
    const MIN_PACKED_PARTS: usize = 2;

    pub fn of(column: impl Into<String>, values: Vec<String>, delimiter: char) -> Self {
        let shapes = ShapeTally::of(&values);
        let positions = PositionStrip::of(values.len(), &shapes.rare_rows());
        Self {
            column: column.into(),
            filled_rows: values.iter().filter(|value| is_filled(value)).count(),
            parts: PartTally::of(&values),
            amounts: AmountSummary::of(&values),
            characters: CharacterChecks::of(&values, delimiter),
            spellings: SpellingGroups::of(&values),
            lengths: LengthTally::of(&values),
            frequent: FrequentValues::of(&values),
            shapes,
            positions,
            values,
        }
    }

    pub fn column(&self) -> &str {
        &self.column
    }

    pub fn values(&self) -> &[String] {
        &self.values
    }

    pub fn rows(&self) -> usize {
        self.values.len()
    }

    pub fn filled_rows(&self) -> usize {
        self.filled_rows
    }

    pub fn shapes(&self) -> &ShapeTally {
        &self.shapes
    }

    pub fn parts(&self) -> &PartTally {
        &self.parts
    }

    pub fn amounts(&self) -> Option<&AmountSummary> {
        self.amounts.as_ref()
    }

    pub fn positions(&self) -> &PositionStrip {
        &self.positions
    }

    pub fn characters(&self) -> &CharacterChecks {
        &self.characters
    }

    pub fn spellings(&self) -> &SpellingGroups {
        &self.spellings
    }

    pub fn lengths(&self) -> &LengthTally {
        &self.lengths
    }

    pub fn frequent(&self) -> &FrequentValues {
        &self.frequent
    }

    pub fn rows_matching(&self, filter: &RowFilter) -> Vec<usize> {
        self.values
            .iter()
            .enumerate()
            .filter(|(row, value)| filter.matches(*row, value))
            .map(|(row, _)| row)
            .collect()
    }

    /// The different values, as written, in the rows the filter shows.
    pub fn distinct_values(&self, filter: &RowFilter) -> Vec<String> {
        let values: BTreeSet<&String> = self
            .rows_matching(filter)
            .into_iter()
            .map(|row| &self.values[row])
            .collect();
        values.into_iter().cloned().collect()
    }

    /// The kind of part most values contain beside others, if the values pack several parts:
    /// such a column is there to be split.
    pub fn packed_part(&self) -> Option<PartKind> {
        let packs_several =
            self.amounts.is_none() && self.parts.parts_per_value() >= Self::MIN_PACKED_PARTS as f64;
        self.parts
            .counts()
            .iter()
            .filter(|count| !matches!(count.kind, PartKind::Word | PartKind::Symbols))
            .find(|count| self.parts.share(count) > Self::MOST_ROWS)
            .filter(|_| packs_several)
            .map(|count| count.kind)
    }

    pub fn is_available(&self, view: ProfileView) -> bool {
        view != ProfileView::Distribution || self.amounts.is_some()
    }

    pub fn has_findings(&self, view: ProfileView) -> bool {
        match view {
            ProfileView::Shapes => self.shapes.has_findings(),
            ProfileView::Distribution => self
                .amounts
                .as_ref()
                .is_some_and(AmountSummary::has_findings),
            ProfileView::Positions => self.positions.has_findings(),
            ProfileView::FrequentValues => self.frequent.has_findings(),
            ProfileView::Characters => self.characters.has_findings(),
            ProfileView::Parts => self.parts.has_findings(),
            ProfileView::Spellings => self.spellings.has_findings(),
            ProfileView::Lengths => self.lengths.has_findings(),
        }
    }

    /// The views worth showing for this column, those with findings first.
    pub fn views(&self) -> Vec<ProfileView> {
        let mut views: Vec<ProfileView> = ProfileView::ALL
            .into_iter()
            .filter(|&view| self.is_available(view))
            .collect();
        views.sort_by_key(|&view| !self.has_findings(view));
        views
    }
}
