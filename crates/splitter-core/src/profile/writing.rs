use super::is_filled;
use crate::csv_source::TextEncoding;
use crate::normalize::HiddenCharacter;
use crate::proposal::RowTally;
use crate::spelling::SpelledWord;
use crate::text::{Run, RunKind, Span};

/// Something in how a value is written that is easy to miss when looking at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CharacterIssue {
    LeadingSpace,
    TrailingSpace,
    DoubleSpace,
    NoBreakSpace,
    ControlCharacter,
    EncodingDamage,
    Delimiter(char),
}

impl CharacterIssue {
    const REPLACEMENT_CHARACTER: char = '\u{FFFD}';

    pub fn all(delimiter: char) -> [Self; 7] {
        [
            Self::LeadingSpace,
            Self::TrailingSpace,
            Self::DoubleSpace,
            Self::NoBreakSpace,
            Self::ControlCharacter,
            Self::EncodingDamage,
            Self::Delimiter(delimiter),
        ]
    }

    /// Where in the value the issue is, empty when the value does not have it.
    pub fn spans(self, value: &str) -> Vec<Span> {
        match self {
            Self::LeadingSpace => {
                let start = value.len() - value.trim_start().len();
                Self::non_empty(0..start)
            }
            Self::TrailingSpace => Self::non_empty(value.trim_end().len()..value.len()),
            Self::DoubleSpace => Self::double_spaces(value),
            Self::NoBreakSpace => {
                Self::character_spans(value, |c| HiddenCharacter::NonBreakingSpace.includes(c))
            }
            Self::ControlCharacter => Self::character_spans(value, char::is_control),
            Self::EncodingDamage if TextEncoding::looks_converted_twice(value) => {
                Self::character_spans(value, |c| !c.is_ascii())
            }
            Self::EncodingDamage => {
                Self::character_spans(value, |c| c == Self::REPLACEMENT_CHARACTER)
            }
            Self::Delimiter(delimiter) => Self::character_spans(value, |c| c == delimiter),
        }
    }

    fn non_empty(span: Span) -> Vec<Span> {
        if span.is_empty() {
            Vec::new()
        } else {
            vec![span]
        }
    }

    fn character_spans(value: &str, is_wanted: impl Fn(char) -> bool) -> Vec<Span> {
        value
            .char_indices()
            .filter(|&(_, character)| is_wanted(character))
            .map(|(index, character)| index..index + character.len_utf8())
            .collect()
    }

    fn double_spaces(value: &str) -> Vec<Span> {
        let inner_start = value.len() - value.trim_start().len();
        let inner = value.trim();
        let mut spans = Vec::new();
        let mut position = inner_start;
        for run in Run::scan(inner) {
            let is_double = run.kind == RunKind::Space && run.text.chars().count() > 1;
            if is_double {
                spans.push(position..position + run.text.len());
            }
            position += run.text.len();
        }
        spans
    }
}

/// For every character issue, how many filled values have it; an issue no value has counts as
/// a passed check.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CharacterChecks {
    rows_by_issue: Vec<(CharacterIssue, usize)>,
}

impl CharacterChecks {
    pub fn of(values: &[String], delimiter: char) -> Self {
        let filled: Vec<&String> = values.iter().filter(|value| is_filled(value)).collect();
        let rows_by_issue = CharacterIssue::all(delimiter)
            .into_iter()
            .map(|issue| {
                let rows = filled
                    .iter()
                    .filter(|value| !issue.spans(value).is_empty())
                    .count();
                (issue, rows)
            })
            .collect();
        Self { rows_by_issue }
    }

    pub fn checks(&self) -> &[(CharacterIssue, usize)] {
        &self.rows_by_issue
    }

    pub fn rows_with(&self, issue: CharacterIssue) -> usize {
        self.rows_by_issue
            .iter()
            .find(|(checked, _)| *checked == issue)
            .map_or(0, |&(_, rows)| rows)
    }

    pub fn has_findings(&self) -> bool {
        self.rows_by_issue.iter().any(|&(_, rows)| rows > 0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpellingVariant {
    pub spelling: String,
    pub rows: usize,
}

/// A frequent word and its rare spellings that differ only in case, umlauts or one letter.
#[derive(Debug, Clone, PartialEq)]
pub struct SpellingGroup {
    pub usual: String,
    pub rows: usize,
    pub variants: Vec<SpellingVariant>,
}

impl SpellingGroup {
    pub fn variant_rows(&self) -> usize {
        self.variants.iter().map(|variant| variant.rows).sum()
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpellingGroups {
    groups: Vec<SpellingGroup>,
}

impl SpellingGroups {
    const MIN_USUAL_ROWS: usize = 5;
    const MAX_VARIANT_SHARE: f64 = 0.1;
    const COMPARED_USUAL_WORDS: usize = 200;
    const VARIANT_EDITS: usize = 1;

    pub fn of(values: &[String]) -> Self {
        let mut tally = RowTally::default();
        for value in values.iter().filter(|value| is_filled(value)) {
            tally.count_row(Self::words(value).map(|(_, word)| word));
        }
        let ranked = tally.ranked();
        let mut groups: Vec<SpellingGroup> = ranked
            .iter()
            .filter(|count| count.rows >= Self::MIN_USUAL_ROWS)
            .take(Self::COMPARED_USUAL_WORDS)
            .map(|count| SpellingGroup {
                usual: count.value.clone(),
                rows: count.rows,
                variants: Vec::new(),
            })
            .collect();
        let usual_words: Vec<SpelledWord> = groups
            .iter()
            .map(|group| SpelledWord::of(&group.usual))
            .collect();
        for count in &ranked {
            let written = SpelledWord::of(&count.value);
            let usual = groups.iter().zip(&usual_words).position(|(group, usual)| {
                group.usual != count.value
                    && count.rows as f64 <= group.rows as f64 * Self::MAX_VARIANT_SHARE
                    && usual.is_written_within(&written, Self::VARIANT_EDITS)
                    && !usual.differs_by_plural_ending(&written)
            });
            if let Some(index) = usual {
                groups[index].variants.push(SpellingVariant {
                    spelling: count.value.clone(),
                    rows: count.rows,
                });
            }
        }
        groups.retain(|group| !group.variants.is_empty());
        Self { groups }
    }

    /// The letter runs of a value with where they start.
    pub fn words(value: &str) -> impl Iterator<Item = (usize, &str)> {
        Run::scan(value)
            .into_iter()
            .scan(0, |position, run| {
                let start = *position;
                *position += run.text.len();
                Some((start, run))
            })
            .filter(|(_, run)| run.kind == RunKind::Letters)
            .map(|(start, run)| (start, run.text))
    }

    pub fn groups(&self) -> &[SpellingGroup] {
        &self.groups
    }

    pub fn has_findings(&self) -> bool {
        !self.groups.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(issue: CharacterIssue, value: &str) -> Vec<&str> {
        issue
            .spans(value)
            .into_iter()
            .map(|span| &value[span])
            .collect()
    }

    #[test]
    fn spaces_are_found_where_they_are() {
        let value = " a  b c ";
        assert_eq!(marked(CharacterIssue::LeadingSpace, value), [" "]);
        assert_eq!(marked(CharacterIssue::TrailingSpace, value), [" "]);
        assert_eq!(marked(CharacterIssue::DoubleSpace, value), ["  "]);
        assert!(marked(CharacterIssue::DoubleSpace, "a b").is_empty());
    }

    #[test]
    fn hidden_characters_and_damage_are_found() {
        assert_eq!(
            marked(CharacterIssue::NoBreakSpace, "12\u{A0}€"),
            ["\u{A0}"]
        );
        assert_eq!(marked(CharacterIssue::ControlCharacter, "a\tb"), ["\t"]);
        assert_eq!(
            marked(CharacterIssue::EncodingDamage, "GrÃ¶ÃŸe"),
            ["Ã", "¶", "Ã", "Ÿ"]
        );
        assert!(marked(CharacterIssue::EncodingDamage, "Größe").is_empty());
        assert_eq!(marked(CharacterIssue::Delimiter(';'), "a;b"), [";"]);
    }

    #[test]
    fn rare_spellings_join_the_usual_word() {
        let mut values = vec!["Gehäuse Silber".to_string(); 40];
        values.push("gehäuse Silber".to_string());
        values.push("Gehause Silber".to_string());
        values.extend(vec!["Gold".to_string(); 3]);
        let groups = SpellingGroups::of(&values);
        assert_eq!(groups.groups().len(), 1);
        let group = &groups.groups()[0];
        assert_eq!(group.usual, "Gehäuse");
        let spellings: Vec<&str> = group
            .variants
            .iter()
            .map(|variant| variant.spelling.as_str())
            .collect();
        assert_eq!(spellings, ["Gehause", "gehäuse"]);
        assert_eq!(group.variant_rows(), 2);
    }

    #[test]
    fn two_frequent_spellings_are_not_variants() {
        let mut values = vec!["Silber".to_string(); 20];
        values.extend(vec!["Silver".to_string(); 20]);
        assert!(!SpellingGroups::of(&values).has_findings());
    }

    #[test]
    fn singular_and_plural_are_no_spelling_variants() {
        let mut values = vec!["750 cc per bottle".to_string(); 40];
        values.push("12 bottles".to_string());
        values.push("6 bottel".to_string());
        let groups = SpellingGroups::of(&values);
        let variants: Vec<&str> = groups.groups()[0]
            .variants
            .iter()
            .map(|variant| variant.spelling.as_str())
            .collect();
        assert_eq!(variants, ["bottel"]);
    }

    #[test]
    fn words_carry_their_positions() {
        let words: Vec<(usize, &str)> = SpellingGroups::words("ab 12cd").collect();
        assert_eq!(words, [(0, "ab"), (5, "cd")]);
    }
}
