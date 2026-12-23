use crate::profile::{Amount, DecimalMark};
use crate::spelling::SpelledWord;
use rayon::prelude::*;
use std::cmp::Ordering;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

/// The rows of a table in the order of one column's values, for looking at them; the file and
/// the output keep their own order. Numbers come before texts, rows without a value come last
/// in either direction, and rows with the same value keep the order of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowOrder {
    rows: Vec<usize>,
}

impl RowOrder {
    /// Sorts rows by their values, given in the order of the file.
    pub fn sorted(values: Vec<(usize, String)>, direction: SortDirection) -> Self {
        let mark = DecimalMark::of_column(values.iter().map(|(_, value)| value.as_str()));
        let mut keyed: Vec<(usize, SortKey)> = values
            .into_par_iter()
            .map(|(row, value)| (row, SortKey::of(value, mark)))
            .collect();
        keyed.par_sort_by(|(_, a), (_, b)| a.compare(b, direction));
        Self {
            rows: keyed.into_iter().map(|(row, _)| row).collect(),
        }
    }

    /// Puts rows that are not sorted above and below the sorted ones.
    pub fn between(self, above: Vec<usize>, below: Vec<usize>) -> Self {
        Self {
            rows: [above, self.rows, below].concat(),
        }
    }

    pub fn rows(&self) -> &[usize] {
        &self.rows
    }

    /// The place of every row in this order, by row.
    pub fn places(&self) -> Vec<usize> {
        let mut places = vec![0; self.rows.len()];
        for (place, &row) in self.rows.iter().enumerate() {
            places[row] = place;
        }
        places
    }

    /// Only these rows, in this order.
    pub fn of_these(&self, rows: &[usize]) -> Vec<usize> {
        let places = self.places();
        let mut arranged = rows.to_vec();
        arranged.sort_unstable_by_key(|&row| places[row]);
        arranged
    }
}

/// What a value is compared by: as a number where it is one, else as a text without regard to
/// upper case and umlauts, with equally spelled texts kept together as written.
enum SortKey {
    Number(f64),
    Text { spelled: String, written: String },
    Empty,
}

impl SortKey {
    fn of(value: String, mark: DecimalMark) -> Self {
        let text = value.trim();
        if text.is_empty() {
            return Self::Empty;
        }
        match Amount::read(text, mark) {
            Some(amount) => Self::Number(amount.value),
            None => Self::Text {
                spelled: SpelledWord::of(text).to_string(),
                written: value,
            },
        }
    }

    fn compare(&self, other: &Self, direction: SortDirection) -> Ordering {
        let ascending = match (self, other) {
            (Self::Empty, Self::Empty) => return Ordering::Equal,
            (Self::Empty, _) => return Ordering::Greater,
            (_, Self::Empty) => return Ordering::Less,
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Number(_), Self::Text { .. }) => Ordering::Less,
            (Self::Text { .. }, Self::Number(_)) => Ordering::Greater,
            (
                Self::Text { spelled, written },
                Self::Text {
                    spelled: other_spelled,
                    written: other_written,
                },
            ) => spelled
                .cmp(other_spelled)
                .then_with(|| written.cmp(other_written)),
        };
        match direction {
            SortDirection::Ascending => ascending,
            SortDirection::Descending => ascending.reverse(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(values: &[&str], direction: SortDirection) -> Vec<String> {
        let numbered = values
            .iter()
            .enumerate()
            .map(|(row, value)| (row, value.to_string()))
            .collect();
        RowOrder::sorted(numbered, direction)
            .rows()
            .iter()
            .map(|&row| values[row].to_string())
            .collect()
    }

    #[test]
    fn numbers_are_compared_as_numbers_in_the_notation_of_the_column() {
        assert_eq!(
            sorted(&["10", "9", "1.200", "2,5"], SortDirection::Ascending),
            ["2,5", "9", "10", "1.200"]
        );
        assert_eq!(
            sorted(&["10", "9", "1,200", "2.5"], SortDirection::Descending),
            ["1,200", "10", "9", "2.5"]
        );
    }

    #[test]
    fn empty_values_come_last_in_both_directions() {
        let values = ["", "b", " ", "a"];
        assert_eq!(
            sorted(&values, SortDirection::Ascending),
            ["a", "b", "", " "]
        );
        assert_eq!(
            sorted(&values, SortDirection::Descending),
            ["b", "a", "", " "]
        );
    }

    #[test]
    fn texts_ignore_case_and_umlauts_and_equal_ones_stay_together() {
        assert_eq!(
            sorted(
                &["Zange", "motor", "Öler", "Motor", "motor", "7"],
                SortDirection::Ascending
            ),
            ["7", "Motor", "motor", "motor", "Öler", "Zange"]
        );
    }

    #[test]
    fn rows_with_the_same_value_keep_the_order_of_the_file() {
        for (direction, expected) in [
            (SortDirection::Ascending, [0, 2, 1, 3]),
            (SortDirection::Descending, [1, 3, 0, 2]),
        ] {
            let values = ["a", "b", "a", "b"].map(str::to_string);
            let numbered = values.into_iter().enumerate().collect();
            assert_eq!(RowOrder::sorted(numbered, direction).rows(), expected);
        }
    }

    #[test]
    fn a_selection_of_rows_follows_the_order() {
        let values = vec![(1, "c".into()), (2, "a".into()), (3, "b".into())];
        let order = RowOrder::sorted(values, SortDirection::Ascending).between(vec![0], vec![4]);
        assert_eq!(order.rows(), [0, 2, 3, 1, 4]);
        assert_eq!(order.of_these(&[0, 1, 3]), [0, 3, 1]);
    }
}
