use crate::text::{Span, SpanRelations};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Whether a vocabulary also takes misspellings of its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TypoTolerance {
    /// Only the spellings in the vocabulary and its aliases; recipes from before typo tolerance.
    #[default]
    Off,
    /// Words close enough to exactly one value are corrected to it, and marked as corrected.
    Auto,
}

impl TypoTolerance {
    pub fn is_off(&self) -> bool {
        *self == Self::Off
    }
}

/// The edits a word may differ by, by its length: short words and codes must match exactly.
struct EditLimit;

impl EditLimit {
    const ONE_EDIT_FROM_LETTERS: usize = 5;
    const TWO_EDITS_FROM_LETTERS: usize = 9;

    fn for_word(word: &SpelledWord) -> usize {
        if word.has_digits {
            return 0;
        }
        match word.letters {
            letters if letters >= Self::TWO_EDITS_FROM_LETTERS => 2,
            letters if letters >= Self::ONE_EDIT_FROM_LETTERS => 1,
            _ => 0,
        }
    }
}

/// A word reduced to how it is spelled: lower case, and German umlauts and ß written out, so
/// `Kühler` and `Kuehler` are the same word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpelledWord {
    folded: Vec<char>,
    letters: usize,
    has_digits: bool,
}

impl std::fmt::Display for SpelledWord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.folded.iter().collect::<String>())
    }
}

impl SpelledWord {
    pub(crate) fn of(word: &str) -> Self {
        let mut folded = Vec::with_capacity(word.len());
        for character in word.chars().flat_map(char::to_lowercase) {
            match character {
                'ä' => folded.extend(['a', 'e']),
                'ö' => folded.extend(['o', 'e']),
                'ü' => folded.extend(['u', 'e']),
                'ß' => folded.extend(['s', 's']),
                other => folded.push(other),
            }
        }
        Self {
            letters: word.chars().count(),
            has_digits: word.chars().any(|character| character.is_ascii_digit()),
            folded,
        }
    }

    /// Whether one word is the other with a plural ending, as `bottle` and `bottles`: both are
    /// grammatical, so neither is a misspelling of the other.
    pub(crate) fn differs_by_plural_ending(&self, other: &SpelledWord) -> bool {
        const PLURAL_ENDINGS: [&str; 5] = ["s", "es", "e", "en", "n"];
        let (shorter, longer) = if self.folded.len() <= other.folded.len() {
            (&self.folded, &other.folded)
        } else {
            (&other.folded, &self.folded)
        };
        let Some(ending) = longer.strip_prefix(shorter.as_slice()) else {
            return false;
        };
        PLURAL_ENDINGS
            .iter()
            .any(|plural| plural.chars().eq(ending.iter().copied()))
    }

    /// Whether `written` is this word with at most `most` edits, fewer when the word is short.
    pub(crate) fn is_written_within(&self, written: &SpelledWord, most: usize) -> bool {
        let limit = EditLimit::for_word(self).min(most);
        self.edits_from(written, limit).is_some()
    }

    /// Edits (insertion, deletion, substitution, swap of neighbours) to turn `written` into this
    /// word, if there are at most `limit`.
    fn edits_from(&self, written: &SpelledWord, limit: usize) -> Option<usize> {
        let (target, source) = (&self.folded, &written.folded);
        if limit == 0 || target.len().abs_diff(source.len()) > limit {
            return (target == source).then_some(0);
        }
        let width = source.len() + 1;
        let mut before_previous: Vec<usize> = vec![0; width];
        let mut previous: Vec<usize> = (0..width).collect();
        let mut current: Vec<usize> = vec![0; width];
        for row in 1..=target.len() {
            current[0] = row;
            let mut row_minimum = current[0];
            for column in 1..width {
                let substitution = usize::from(target[row - 1] != source[column - 1]);
                let mut edits = (previous[column] + 1)
                    .min(current[column - 1] + 1)
                    .min(previous[column - 1] + substitution);
                let is_swap = row > 1
                    && column > 1
                    && target[row - 1] == source[column - 2]
                    && target[row - 2] == source[column - 1];
                if is_swap {
                    edits = edits.min(before_previous[column - 2] + 1);
                }
                current[column] = edits;
                row_minimum = row_minimum.min(edits);
            }
            if row_minimum > limit {
                return None;
            }
            std::mem::swap(&mut before_previous, &mut previous);
            std::mem::swap(&mut previous, &mut current);
        }
        let edits = previous[source.len()];
        (edits <= limit).then_some(edits)
    }
}

/// A value of the vocabulary, word by word.
#[derive(Debug, Clone)]
struct SpelledValue {
    canonical: String,
    words: Vec<SpelledWord>,
}

impl SpelledValue {
    fn new(canonical: &str) -> Self {
        Self {
            canonical: canonical.to_string(),
            words: Word::scan(canonical)
                .map(|word| SpelledWord::of(word.text))
                .collect(),
        }
    }

    /// The edits from the written words to this value, if every word is within its limit.
    fn edits_from(&self, written: &[SpelledWord]) -> Option<usize> {
        if written.len() != self.words.len() {
            return None;
        }
        self.words
            .iter()
            .zip(written)
            .map(|(word, written)| word.edits_from(written, EditLimit::for_word(word)))
            .sum()
    }
}

/// A run of letters and digits in a cell.
#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    start: usize,
}

impl<'a> Word<'a> {
    fn scan(text: &'a str) -> impl Iterator<Item = Word<'a>> {
        text.split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(move |word| Word {
                text: word,
                start: word.as_ptr() as usize - text.as_ptr() as usize,
            })
    }

    fn end(&self) -> usize {
        self.start + self.text.len()
    }
}

/// Text in a cell that was taken for a value although it is spelled differently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellingCorrection {
    pub span: Span,
    pub value: String,
}

/// Finds misspelled values of a vocabulary in cells.
#[derive(Debug, Clone)]
pub struct Speller {
    values: Vec<SpelledValue>,
    word_counts: Vec<usize>,
    not_typos: BTreeSet<Vec<char>>,
}

impl Speller {
    pub fn new<'v>(values: impl IntoIterator<Item = &'v String>, not_typos: &[String]) -> Self {
        let values: Vec<SpelledValue> = values
            .into_iter()
            .map(|value| SpelledValue::new(value))
            .filter(|value| !value.words.is_empty())
            .collect();
        let mut word_counts: Vec<usize> = values.iter().map(|value| value.words.len()).collect();
        word_counts.sort_unstable_by(|first, second| second.cmp(first));
        word_counts.dedup();
        Self {
            values,
            word_counts,
            not_typos: not_typos
                .iter()
                .map(|text| Self::folded_text(text))
                .collect(),
        }
    }

    fn folded_text(text: &str) -> Vec<char> {
        let words: Vec<Vec<char>> = Word::scan(text)
            .map(|word| SpelledWord::of(word.text).folded)
            .collect();
        words.join(&' ')
    }

    /// The one value nearest to the written text, if exactly one is within the limits.
    pub fn correct(&self, written: &str) -> Option<&str> {
        let words: Vec<SpelledWord> = Word::scan(written)
            .map(|word| SpelledWord::of(word.text))
            .collect();
        self.nearest(&words, written)
    }

    fn nearest(&self, words: &[SpelledWord], written: &str) -> Option<&str> {
        let mut nearest: Option<(usize, &SpelledValue)> = None;
        let mut is_tie = false;
        for value in &self.values {
            let Some(edits) = value.edits_from(words) else {
                continue;
            };
            match nearest {
                Some((best, _)) if edits > best => {}
                Some((best, _)) if edits == best => is_tie = true,
                _ => {
                    nearest = Some((edits, value));
                    is_tie = false;
                }
            }
        }
        let (_, value) = nearest.filter(|_| !is_tie)?;
        let is_declared_no_typo =
            !self.not_typos.is_empty() && self.not_typos.contains(&Self::folded_text(written));
        (!is_declared_no_typo).then_some(value.canonical.as_str())
    }

    /// Misspelled values in a cell, outside the spans already taken.
    pub fn corrections(&self, cell: &str, taken: &[Span]) -> Vec<SpellingCorrection> {
        let words: Vec<Word> = Word::scan(cell).collect();
        let spelled: Vec<SpelledWord> = words
            .iter()
            .map(|word| SpelledWord::of(word.text))
            .collect();
        let mut corrections = Vec::new();
        let mut first = 0;
        while first < words.len() {
            let found = self.word_counts.iter().find_map(|&count| {
                let last = first + count - 1;
                let span = words[first].start..words.get(last)?.end();
                if taken.iter().any(|taken| span.overlaps(taken)) {
                    return None;
                }
                let value = self.nearest(&spelled[first..=last], &cell[span.clone()])?;
                Some((
                    count,
                    SpellingCorrection {
                        span,
                        value: value.to_string(),
                    },
                ))
            });
            match found {
                Some((count, correction)) => {
                    corrections.push(correction);
                    first += count;
                }
                None => first += 1,
            }
        }
        corrections
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speller(values: &[&str]) -> Speller {
        let values: Vec<String> = values.iter().map(|value| value.to_string()).collect();
        Speller::new(&values, &[])
    }

    #[test]
    fn a_word_one_edit_away_is_corrected() {
        let speller = speller(&["Lenovo", "Dell"]);
        assert_eq!(speller.correct("Lenvo"), Some("Lenovo"));
        assert_eq!(speller.correct("Lneovo"), Some("Lenovo"));
        assert_eq!(speller.correct("Lenovoo"), Some("Lenovo"));
    }

    #[test]
    fn short_words_and_codes_must_match_exactly() {
        let speller = speller(&["Dell", "HP", "i5-1335U"]);
        assert_eq!(speller.correct("Del"), None);
        assert_eq!(speller.correct("HQ"), None);
        assert_eq!(speller.correct("i5-1345U"), None);
    }

    #[test]
    fn long_words_allow_two_edits_and_umlauts_are_no_edits() {
        let speller = speller(&["Betriebssystem", "Kühler"]);
        assert_eq!(speller.correct("Betriebsystm"), Some("Betriebssystem"));
        assert_eq!(speller.correct("Kuehler"), Some("Kühler"));
        assert_eq!(speller.correct("Betrbsystm"), None);
    }

    #[test]
    fn a_tie_is_left_alone() {
        let speller = speller(&["Silber", "Silver"]);
        assert_eq!(speller.correct("Silbar"), Some("Silber"));
        assert_eq!(speller.correct("Silker"), None);
    }

    #[test]
    fn words_declared_no_typo_stay_as_written() {
        let values = vec!["Lenovo".to_string()];
        let speller = Speller::new(&values, &["lenova".to_string()]);
        assert_eq!(speller.correct("Lenova"), None);
        assert_eq!(speller.correct("Lenvo"), Some("Lenovo"));
    }

    #[test]
    fn corrections_are_found_in_a_cell_word_by_word() {
        let speller = speller(&["Windows Home", "Lenovo"]);
        let cell = "Lenvo ThinkPad, Windos Home, Lenovo";
        let exact_lenovo: Span = 29..35;
        let corrections = speller.corrections(cell, &[exact_lenovo]);
        let found: Vec<(&str, &str)> = corrections
            .iter()
            .map(|correction| (&cell[correction.span.clone()], correction.value.as_str()))
            .collect();
        assert_eq!(
            found,
            [("Lenvo", "Lenovo"), ("Windos Home", "Windows Home")]
        );
    }
}
