use super::is_filled;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// The mark a column writes before the decimals; the other mark groups thousands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecimalMark {
    #[default]
    Comma,
    Point,
}

impl DecimalMark {
    const GROUP_DIGITS: usize = 3;

    fn of_character(character: char) -> Option<Self> {
        match character {
            ',' => Some(Self::Comma),
            '.' => Some(Self::Point),
            _ => None,
        }
    }

    pub fn character(self) -> char {
        match self {
            Self::Comma => ',',
            Self::Point => '.',
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Comma => Self::Point,
            Self::Point => Self::Comma,
        }
    }

    /// The mark most numbers of a column show beyond doubt; a comma when none does.
    pub fn of_column<'v>(values: impl IntoIterator<Item = &'v str>) -> Self {
        let (mut commas, mut points) = (0, 0);
        for value in values {
            let shown =
                WrittenAmount::split(value).and_then(|written| Self::shown_by(written.number));
            match shown {
                Some(Self::Comma) => commas += 1,
                Some(Self::Point) => points += 1,
                None => {}
            }
        }
        if points > commas {
            Self::Point
        } else {
            Self::Comma
        }
    }

    /// The last of two different marks is the decimal mark, a repeated mark groups thousands,
    /// and a single mark is decimal unless exactly three digits follow it.
    fn shown_by(number: &str) -> Option<Self> {
        let marks: Vec<(usize, Self)> = number
            .char_indices()
            .filter_map(|(index, character)| Some((index, Self::of_character(character)?)))
            .collect();
        let &(last_index, last) = marks.last()?;
        if marks.iter().any(|&(_, mark)| mark != last) {
            return Some(last);
        }
        if marks.len() > 1 {
            return Some(last.other());
        }
        let digits_after = number[last_index + 1..].len();
        (digits_after != Self::GROUP_DIGITS).then_some(last)
    }
}

/// A number in German or English notation with an optional currency symbol: `1.299,00 €`,
/// `-3,5`, `$ 12.50`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Amount {
    pub value: f64,
    pub currency: Option<char>,
}

impl Amount {
    pub fn read(text: &str, mark: DecimalMark) -> Option<Self> {
        let written = WrittenAmount::split(text)?;
        let grouping = mark.other().character();
        let mut groups = written.number.split(mark.character());
        let whole = groups.next()?;
        let decimals = groups.next();
        if groups.next().is_some() || !Self::groups_thousands(whole, grouping) {
            return None;
        }
        let mut plain = whole.replace(grouping, "");
        if let Some(decimals) = decimals {
            if decimals.contains(grouping) {
                return None;
            }
            plain = format!("{plain}.{decimals}");
        }
        let magnitude: f64 = plain.parse().ok()?;
        Some(Self {
            value: if written.is_negative {
                -magnitude
            } else {
                magnitude
            },
            currency: written.currency,
        })
    }

    fn groups_thousands(whole: &str, grouping: char) -> bool {
        let mut groups = whole.split(grouping);
        let first_is_short = groups
            .next()
            .is_some_and(|first| (1..=DecimalMark::GROUP_DIGITS).contains(&first.len()));
        let rest: Vec<&str> = groups.collect();
        rest.is_empty()
            || (first_is_short
                && rest
                    .iter()
                    .all(|group| group.len() == DecimalMark::GROUP_DIGITS))
    }

    /// Whether the text is a zero in either notation.
    pub fn is_written_zero(text: &str) -> bool {
        [DecimalMark::Comma, DecimalMark::Point]
            .into_iter()
            .filter_map(|mark| Self::read(text, mark))
            .any(|amount| amount.is_zero())
    }

    pub fn is_zero(&self) -> bool {
        self.value == 0.0
    }
}

/// An amount taken apart into sign, digits with their marks, and currency symbol.
struct WrittenAmount<'a> {
    is_negative: bool,
    number: &'a str,
    currency: Option<char>,
}

impl<'a> WrittenAmount<'a> {
    const CURRENCY_SYMBOLS: [char; 5] = ['€', '$', '£', '¥', '₹'];
    const MINUS_SIGNS: [char; 2] = ['-', '−'];
    const PLUS_SIGN: char = '+';

    fn split(text: &'a str) -> Option<Self> {
        let mut rest = text.trim();
        let mut currency = None;
        if let Some(symbol) = rest.chars().next().filter(Self::is_currency) {
            currency = Some(symbol);
            rest = rest[symbol.len_utf8()..].trim_start();
        }
        let mut is_negative = false;
        if let Some(sign) = rest
            .chars()
            .next()
            .filter(|sign| Self::MINUS_SIGNS.contains(sign) || *sign == Self::PLUS_SIGN)
        {
            is_negative = sign != Self::PLUS_SIGN;
            rest = &rest[sign.len_utf8()..];
        }
        if let Some(symbol) = rest.chars().next_back().filter(Self::is_currency) {
            if currency.is_some() {
                return None;
            }
            currency = Some(symbol);
            rest = rest[..rest.len() - symbol.len_utf8()].trim_end();
        }
        let is_number = rest.starts_with(|c: char| c.is_ascii_digit())
            && rest.ends_with(|c: char| c.is_ascii_digit())
            && rest
                .chars()
                .all(|c| c.is_ascii_digit() || DecimalMark::of_character(c).is_some());
        is_number.then_some(Self {
            is_negative,
            number: rest,
            currency,
        })
    }

    fn is_currency(character: &char) -> bool {
        Self::CURRENCY_SYMBOLS.contains(character)
    }
}

/// Lower quartile, median and upper quartile, and the range outside of which a value stands out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quartiles {
    pub lower: f64,
    pub median: f64,
    pub upper: f64,
}

impl Quartiles {
    const OUTLIER_SPREADS: f64 = 3.0;
    const LOWER_SHARE: f64 = 0.25;
    const MEDIAN_SHARE: f64 = 0.5;
    const UPPER_SHARE: f64 = 0.75;

    fn of_sorted(sorted: &[f64]) -> Option<Self> {
        let last_index = sorted.len().checked_sub(1)? as f64;
        let at = |share: f64| sorted[(last_index * share).round() as usize];
        Some(Self {
            lower: at(Self::LOWER_SHARE),
            median: at(Self::MEDIAN_SHARE),
            upper: at(Self::UPPER_SHARE),
        })
    }

    /// Values beyond three times the spread between the quartiles stand out.
    pub fn usual(&self) -> AmountRange {
        let reach = Self::OUTLIER_SPREADS * (self.upper - self.lower);
        AmountRange::closed(self.lower - reach, self.upper + reach)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AmountRange {
    pub min: f64,
    pub max: f64,
    pub includes_max: bool,
}

impl AmountRange {
    fn closed(min: f64, max: f64) -> Self {
        Self {
            min,
            max,
            includes_max: true,
        }
    }

    pub fn contains(&self, value: f64) -> bool {
        self.min <= value && (value < self.max || (self.includes_max && value == self.max))
    }
}

/// Which amounts a click on the distribution means.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AmountFilter {
    Within(AmountRange),
    Outside(AmountRange),
    Unreadable,
}

impl AmountFilter {
    pub fn zero() -> Self {
        Self::Within(AmountRange::closed(0.0, 0.0))
    }

    pub fn admits(&self, amount: Option<Amount>) -> bool {
        match (self, amount) {
            (Self::Within(range), Some(amount)) => range.contains(amount.value),
            (Self::Outside(range), Some(amount)) => !range.contains(amount.value),
            (Self::Unreadable, None) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AmountBin {
    pub range: AmountRange,
    pub rows: usize,
}

/// Whole numbers that are all different and mostly rising, such as article or row numbers: they
/// name rows and count nothing, so they get no distribution of amounts.
struct Identifiers;

impl Identifiers {
    const MIN_ROWS: usize = 20;
    const MIN_RISING_SHARE: f64 = 0.9;

    fn are(in_file_order: &[f64], sorted: &[f64]) -> bool {
        let are_whole = in_file_order.iter().all(|number| number.fract() == 0.0);
        let are_distinct = sorted.windows(2).all(|pair| pair[0] < pair[1]);
        let rising = in_file_order
            .windows(2)
            .filter(|pair| pair[0] < pair[1])
            .count();
        in_file_order.len() >= Self::MIN_ROWS
            && are_whole
            && are_distinct
            && crate::share(rising, in_file_order.len() - 1) >= Self::MIN_RISING_SHARE
    }
}

/// The distribution of a column whose values mostly read as numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct AmountSummary {
    mark: DecimalMark,
    readable_rows: usize,
    unreadable_rows: usize,
    zero_rows: usize,
    outlier_rows: usize,
    smallest: f64,
    largest: f64,
    quartiles: Quartiles,
    bins: Vec<AmountBin>,
}

impl AmountSummary {
    const MIN_READABLE_SHARE: f64 = 0.5;
    const BINS: usize = 20;
    const LOGARITHMIC_FROM_RATIO: f64 = 100.0;

    pub fn of(values: &[String]) -> Option<Self> {
        let filled: Vec<&str> = values
            .iter()
            .map(String::as_str)
            .filter(|value| is_filled(value))
            .collect();
        let mark = DecimalMark::of_column(filled.iter().copied());
        let amounts: Vec<Amount> = filled
            .iter()
            .filter_map(|value| Amount::read(value, mark))
            .collect();
        if crate::share(amounts.len(), filled.len()) < Self::MIN_READABLE_SHARE {
            return None;
        }
        let in_file_order: Vec<f64> = amounts.iter().map(|amount| amount.value).collect();
        let mut sorted = in_file_order.clone();
        sorted.sort_by(f64::total_cmp);
        if Identifiers::are(&in_file_order, &sorted) {
            return None;
        }
        let quartiles = Quartiles::of_sorted(&sorted)?;
        let usual = quartiles.usual();
        let (smallest, largest) = (sorted[0], sorted[sorted.len() - 1]);
        Some(Self {
            mark,
            readable_rows: amounts.len(),
            unreadable_rows: filled.len() - amounts.len(),
            zero_rows: amounts.iter().filter(|amount| amount.is_zero()).count(),
            outlier_rows: sorted
                .iter()
                .filter(|&&value| !usual.contains(value))
                .count(),
            smallest,
            largest,
            quartiles,
            bins: Self::binned(&sorted, smallest, largest),
        })
    }

    fn binned(sorted: &[f64], smallest: f64, largest: f64) -> Vec<AmountBin> {
        let edges = Self::edges(smallest, largest);
        edges
            .windows(2)
            .enumerate()
            .map(|(index, edge)| {
                let range = AmountRange {
                    min: edge[0],
                    max: edge[1],
                    includes_max: index + 2 == edges.len(),
                };
                let rows = sorted
                    .iter()
                    .filter(|&&value| range.contains(value))
                    .count();
                AmountBin { range, rows }
            })
            .collect()
    }

    /// Equal steps, or equal ratios when the values span several orders of magnitude.
    fn edges(smallest: f64, largest: f64) -> Vec<f64> {
        if smallest == largest {
            return vec![smallest, largest];
        }
        let is_logarithmic = smallest > 0.0 && largest / smallest >= Self::LOGARITHMIC_FROM_RATIO;
        (0..=Self::BINS)
            .map(|step| {
                let fraction = step as f64 / Self::BINS as f64;
                if is_logarithmic {
                    smallest * (largest / smallest).powf(fraction)
                } else {
                    smallest + (largest - smallest) * fraction
                }
            })
            .collect()
    }

    pub fn mark(&self) -> DecimalMark {
        self.mark
    }

    pub fn readable_rows(&self) -> usize {
        self.readable_rows
    }

    pub fn unreadable_rows(&self) -> usize {
        self.unreadable_rows
    }

    pub fn zero_rows(&self) -> usize {
        self.zero_rows
    }

    pub fn outlier_rows(&self) -> usize {
        self.outlier_rows
    }

    pub fn smallest(&self) -> f64 {
        self.smallest
    }

    pub fn largest(&self) -> f64 {
        self.largest
    }

    pub fn quartiles(&self) -> Quartiles {
        self.quartiles
    }

    pub fn bins(&self) -> &[AmountBin] {
        &self.bins
    }

    pub fn outliers(&self) -> AmountFilter {
        AmountFilter::Outside(self.quartiles.usual())
    }

    pub fn has_findings(&self) -> bool {
        self.zero_rows > 0 || self.outlier_rows > 0 || self.unreadable_rows > 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LengthBin {
    pub lengths: RangeInclusive<usize>,
    pub rows: usize,
}

/// Characters per filled value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LengthTally {
    bins: Vec<LengthBin>,
    quartiles: Option<Quartiles>,
    long_rows: usize,
}

impl LengthTally {
    const BINS: usize = 20;
    const MUCH_LONGER_THAN_MEDIAN: f64 = 1.5;

    /// Beyond the quartile fence and clearly longer than the median: when most values share one
    /// length, the fence alone would count every value a character longer.
    fn longest_usual(quartiles: Quartiles) -> f64 {
        let fence = quartiles.usual().max;
        fence.max(quartiles.median * Self::MUCH_LONGER_THAN_MEDIAN)
    }

    pub fn of(values: &[String]) -> Self {
        let mut lengths: Vec<usize> = values
            .iter()
            .filter(|value| is_filled(value))
            .map(|value| value.chars().count())
            .collect();
        lengths.sort_unstable();
        let (Some(&shortest), Some(&longest)) = (lengths.first(), lengths.last()) else {
            return Self::default();
        };
        let as_numbers: Vec<f64> = lengths.iter().map(|&length| length as f64).collect();
        let quartiles = Quartiles::of_sorted(&as_numbers);
        let long_rows = quartiles.map_or(0, |quartiles| {
            let longest_usual = Self::longest_usual(quartiles);
            as_numbers
                .iter()
                .filter(|&&length| length > longest_usual)
                .count()
        });
        let width = (longest - shortest + 1).div_ceil(Self::BINS);
        let bins = (shortest..=longest)
            .step_by(width)
            .map(|first| {
                let lengths_in_bin = first..=(first + width - 1).min(longest);
                let rows = lengths
                    .iter()
                    .filter(|length| lengths_in_bin.contains(length))
                    .count();
                LengthBin {
                    lengths: lengths_in_bin,
                    rows,
                }
            })
            .collect();
        Self {
            bins,
            quartiles,
            long_rows,
        }
    }

    pub fn bins(&self) -> &[LengthBin] {
        &self.bins
    }

    pub fn quartiles(&self) -> Option<Quartiles> {
        self.quartiles
    }

    pub fn long_rows(&self) -> usize {
        self.long_rows
    }

    pub fn has_findings(&self) -> bool {
        self.long_rows > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, mark: DecimalMark) -> Option<f64> {
        Amount::read(text, mark).map(|amount| amount.value)
    }

    #[test]
    fn german_amounts_read_with_groups_decimals_and_currency() {
        assert_eq!(read("1.299,00 €", DecimalMark::Comma), Some(1299.0));
        assert_eq!(read("12,50€", DecimalMark::Comma), Some(12.5));
        assert_eq!(read("€ -3,5", DecimalMark::Comma), Some(-3.5));
        assert_eq!(read("1.299", DecimalMark::Comma), Some(1299.0));
        assert_eq!(read("0", DecimalMark::Comma), Some(0.0));
    }

    #[test]
    fn english_amounts_read_with_a_point() {
        assert_eq!(read("$1,299.00", DecimalMark::Point), Some(1299.0));
        assert_eq!(read("12.50", DecimalMark::Point), Some(12.5));
    }

    #[test]
    fn text_and_broken_groups_are_not_amounts() {
        assert_eq!(read("12.50", DecimalMark::Comma), None);
        assert_eq!(read("1.29,00", DecimalMark::Comma), None);
        assert_eq!(read("12,5,0", DecimalMark::Comma), None);
        assert_eq!(read("ca. 12", DecimalMark::Comma), None);
        assert_eq!(read("€ 12 €", DecimalMark::Comma), None);
        assert_eq!(read("05.01.2024", DecimalMark::Comma), None);
    }

    #[test]
    fn the_column_decides_the_decimal_mark() {
        let german = ["1.299", "12,50 €", "3,99"];
        let english = ["1,299", "12.50", "3.99"];
        assert_eq!(DecimalMark::of_column(german), DecimalMark::Comma);
        assert_eq!(DecimalMark::of_column(english), DecimalMark::Point);
        assert_eq!(DecimalMark::of_column(["1.299"]), DecimalMark::Comma);
    }

    #[test]
    fn widely_spread_amounts_get_logarithmic_bins() {
        let edges = AmountSummary::edges(1.0, 10_000.0);
        assert_eq!(edges.len(), AmountSummary::BINS + 1);
        let middle = edges[AmountSummary::BINS / 2];
        assert!((middle - 100.0).abs() < 1e-9);
    }
}
