use super::is_filled;
use crate::proposal::{RowTally, ValueCount};
use crate::shape::Shape;
use std::collections::BTreeMap;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeCount {
    pub shape: Shape,
    pub rows: Vec<usize>,
}

impl ShapeCount {
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn example_row(&self) -> usize {
        self.rows[0]
    }
}

/// How the filled values are built: digit runs, letter runs and symbols, most frequent first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShapeTally {
    counts: Vec<ShapeCount>,
    filled_rows: usize,
}

impl ShapeTally {
    pub const RARE_SHARE: f64 = 0.003;
    pub const MIN_COMMON_COVERAGE: f64 = 0.95;

    pub fn of(values: &[String]) -> Self {
        let mut rows_by_shape: BTreeMap<Shape, Vec<usize>> = BTreeMap::new();
        for (row, value) in values.iter().enumerate() {
            if is_filled(value) {
                rows_by_shape
                    .entry(Shape::generic(value))
                    .or_default()
                    .push(row);
            }
        }
        let mut counts: Vec<ShapeCount> = rows_by_shape
            .into_iter()
            .map(|(shape, rows)| ShapeCount { shape, rows })
            .collect();
        counts.sort_by_key(|count| std::cmp::Reverse(count.row_count()));
        Self {
            filled_rows: counts.iter().map(ShapeCount::row_count).sum(),
            counts,
        }
    }

    pub fn counts(&self) -> &[ShapeCount] {
        &self.counts
    }

    pub fn share(&self, count: &ShapeCount) -> f64 {
        crate::share(count.row_count(), self.filled_rows)
    }

    /// Shapes too rare to be meant, reported only when the other shapes cover nearly all rows,
    /// so that a small or varied column does not report every odd value.
    pub fn rare(&self) -> impl Iterator<Item = &ShapeCount> {
        let (rare, common): (Vec<&ShapeCount>, Vec<&ShapeCount>) = self
            .counts
            .iter()
            .partition(|count| self.share(count) < Self::RARE_SHARE);
        let common_rows: usize = common.iter().map(|count| count.row_count()).sum();
        let is_reportable =
            crate::share(common_rows, self.filled_rows) >= Self::MIN_COMMON_COVERAGE;
        rare.into_iter().filter(move |_| is_reportable)
    }

    /// The shapes that are not rare.
    pub fn common(&self) -> impl Iterator<Item = &ShapeCount> {
        self.counts
            .iter()
            .filter(|count| self.share(count) >= Self::RARE_SHARE)
    }

    /// The shapes that are not rare, written out, as kept columns expect them in the next files.
    pub fn common_shapes(&self) -> Vec<String> {
        self.common().map(|count| count.shape.display()).collect()
    }

    /// Whether shapes outside the expected ones stay as rare as a rare shape.
    pub fn meets(&self, expected: &[String]) -> bool {
        let unexpected_rows: usize = self.unexpected(expected).map(ShapeCount::row_count).sum();
        crate::share(unexpected_rows, self.filled_rows) < Self::RARE_SHARE
    }

    /// The shapes outside the expected ones, most frequent first.
    pub fn unexpected<'a>(
        &'a self,
        expected: &'a [String],
    ) -> impl Iterator<Item = &'a ShapeCount> + 'a {
        self.counts
            .iter()
            .filter(|count| !expected.contains(&count.shape.display()))
    }

    pub fn rare_rows(&self) -> Vec<usize> {
        let mut rows: Vec<usize> = self
            .rare()
            .flat_map(|count| count.rows.iter().copied())
            .collect();
        rows.sort_unstable();
        rows
    }

    pub fn has_findings(&self) -> bool {
        self.rare().next().is_some()
    }
}

/// The most frequent filled values, and values that stand for "no value".
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrequentValues {
    top: Vec<ValueCount>,
    distinct: usize,
    placeholders: Vec<ValueCount>,
}

impl FrequentValues {
    pub const SHOWN: usize = 20;
    const PLACEHOLDERS: [&str; 11] = [
        "-", "--", "?", "n/a", "N/A", "NULL", "null", "NaN", "k.A.", "k. A.", "none",
    ];

    pub fn of(values: &[String]) -> Self {
        let mut tally = RowTally::default();
        for value in values.iter().filter(|value| is_filled(value)) {
            tally.count(value);
        }
        let ranked = tally.ranked();
        let placeholders = ranked
            .iter()
            .filter(|count| Self::is_placeholder(&count.value))
            .cloned()
            .collect();
        Self {
            distinct: ranked.len(),
            top: ranked.into_iter().take(Self::SHOWN).collect(),
            placeholders,
        }
    }

    /// A written-out "no value", or a value without any letter or digit.
    pub fn is_placeholder(value: &str) -> bool {
        let trimmed = value.trim();
        Self::PLACEHOLDERS.contains(&trimmed) || !trimmed.chars().any(char::is_alphanumeric)
    }

    pub fn top(&self) -> &[ValueCount] {
        &self.top
    }

    pub fn distinct(&self) -> usize {
        self.distinct
    }

    pub fn placeholders(&self) -> &[ValueCount] {
        &self.placeholders
    }

    pub fn has_findings(&self) -> bool {
        !self.placeholders.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PositionBlock {
    pub rows: Range<usize>,
    pub marked: usize,
}

/// Where in the file marked rows sit: the rows split into equal blocks, and the narrow stretch
/// that holds most marked rows, if there is one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PositionStrip {
    blocks: Vec<PositionBlock>,
    total_rows: usize,
    marked_rows: usize,
}

impl PositionStrip {
    pub const BLOCKS: usize = 60;
    const CLUSTER_SHARE: f64 = 0.8;
    const CLUSTER_MAX_SPAN: f64 = 0.2;
    const CLUSTER_MIN_ROWS: usize = 3;

    pub fn of(total_rows: usize, sorted_marked: &[usize]) -> Self {
        let block_count = Self::BLOCKS.min(total_rows);
        let blocks = (0..block_count)
            .map(|block| {
                let rows = block * total_rows / block_count..(block + 1) * total_rows / block_count;
                let marked_before =
                    |row: usize| sorted_marked.partition_point(|&marked| marked < row);
                let marked = marked_before(rows.end) - marked_before(rows.start);
                PositionBlock { rows, marked }
            })
            .collect();
        Self {
            blocks,
            total_rows,
            marked_rows: sorted_marked.len(),
        }
    }

    pub fn blocks(&self) -> &[PositionBlock] {
        &self.blocks
    }

    pub fn marked_rows(&self) -> usize {
        self.marked_rows
    }

    /// The shortest run of blocks holding most marked rows, if it spans only a small part of
    /// the file.
    pub fn cluster(&self) -> Option<Range<usize>> {
        if self.marked_rows < Self::CLUSTER_MIN_ROWS {
            return None;
        }
        let needed = (self.marked_rows as f64 * Self::CLUSTER_SHARE).ceil() as usize;
        let mut shortest: Option<Range<usize>> = None;
        let (mut first, mut held) = (0, 0);
        for block in &self.blocks {
            held += block.marked;
            while held - self.blocks[first].marked >= needed {
                held -= self.blocks[first].marked;
                first += 1;
            }
            let rows = self.blocks[first].rows.start..block.rows.end;
            let is_shorter = shortest.as_ref().is_none_or(|best| rows.len() < best.len());
            if held >= needed && is_shorter {
                shortest = Some(rows);
            }
        }
        shortest.filter(|rows| crate::share(rows.len(), self.total_rows) <= Self::CLUSTER_MAX_SPAN)
    }

    pub fn has_findings(&self) -> bool {
        self.cluster().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_rows_close_together_form_a_cluster() {
        let marked: Vec<usize> = (500..520).chain([900]).collect();
        let strip = PositionStrip::of(1_000, &marked);
        assert_eq!(strip.blocks().len(), PositionStrip::BLOCKS);
        let cluster = strip.cluster().expect("a cluster");
        assert!(cluster.contains(&500) && cluster.contains(&519));
        assert!(!cluster.contains(&900));
    }

    #[test]
    fn marked_rows_spread_over_the_file_form_no_cluster() {
        let marked: Vec<usize> = (0..1_000).step_by(50).collect();
        assert_eq!(PositionStrip::of(1_000, &marked).cluster(), None);
    }

    #[test]
    fn a_short_file_has_one_block_per_row() {
        let strip = PositionStrip::of(7, &[3]);
        assert_eq!(strip.blocks().len(), 7);
        assert_eq!(strip.blocks()[3].marked, 1);
    }

    #[test]
    fn a_column_meets_the_shapes_it_was_kept_with() {
        let kept = ShapeTally::of(&["12 €".to_string(), "3 €".to_string()]);
        let expected = kept.common_shapes();
        let next = ShapeTally::of(&["7 €".to_string(), "9 €".to_string()]);
        let changed = ShapeTally::of(&["7 €".to_string(), "9 Euro".to_string()]);
        assert!(next.meets(&expected));
        assert!(!changed.meets(&expected));
    }

    #[test]
    fn placeholders_are_listed_and_words_are_not() {
        assert!(FrequentValues::is_placeholder(" k.A. "));
        assert!(FrequentValues::is_placeholder("***"));
        assert!(!FrequentValues::is_placeholder("Silber"));
        assert!(!FrequentValues::is_placeholder("0"));
    }
}
