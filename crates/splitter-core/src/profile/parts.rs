use super::is_filled;
use crate::text::{Run, RunKind, Span, SpanRelations, Tokenizer};
use std::collections::BTreeMap;

/// What a part of a value is made of, judged from its characters only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartKind {
    Word,
    Number { digits: usize },
    SeparatedNumber,
    NumberWithSuffix,
    Code,
    Symbols,
    Bracketed,
}

impl PartKind {
    pub fn of_text(text: &str) -> Self {
        let runs = Run::scan(text);
        let has_kind = |kind: RunKind| runs.iter().any(|run| run.kind == kind);
        match (has_kind(RunKind::Number), has_kind(RunKind::Letters)) {
            (false, false) => Self::Symbols,
            (false, true) => Self::Word,
            (true, _) => match runs.as_slice() {
                [number] if number.text.chars().all(|c| c.is_ascii_digit()) => Self::Number {
                    digits: number.text.len(),
                },
                [_] => Self::SeparatedNumber,
                [_, suffix @ ..] if suffix.iter().all(|run| run.kind != RunKind::Number) => {
                    Self::NumberWithSuffix
                }
                _ => Self::Code,
            },
        }
    }
}

/// A token of a value, or a bracketed stretch taken as one part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    pub span: Span,
}

impl Part {
    const BRACKETS: [(char, char); 2] = [('(', ')'), ('[', ']')];

    pub fn scan(value: &str) -> Vec<Part> {
        let bracketed = Self::bracketed_spans(value);
        let tokens = Tokenizer::default()
            .tokenize(value)
            .into_iter()
            .filter(|token| !token.span.lies_within_any(&bracketed))
            .map(|token| Part {
                kind: PartKind::of_text(&token.text),
                span: token.span,
            });
        let mut parts: Vec<Part> = bracketed
            .iter()
            .map(|span| Part {
                kind: PartKind::Bracketed,
                span: span.clone(),
            })
            .chain(tokens)
            .collect();
        parts.sort_by_key(|part| part.span.start);
        parts
    }

    fn bracketed_spans(value: &str) -> Vec<Span> {
        let mut spans = Vec::new();
        let mut searched_from = 0;
        while let Some((open_index, closing)) =
            value[searched_from..]
                .char_indices()
                .find_map(|(index, character)| {
                    let (_, closing) =
                        Self::BRACKETS.iter().find(|(open, _)| *open == character)?;
                    Some((searched_from + index, *closing))
                })
        {
            let after_open = open_index + 1;
            match value[after_open..].find(closing) {
                Some(length) => {
                    let end = after_open + length + closing.len_utf8();
                    spans.push(open_index..end);
                    searched_from = end;
                }
                None => searched_from = after_open,
            }
        }
        spans
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PartCount {
    pub kind: PartKind,
    pub rows: usize,
    pub occurrences: usize,
}

/// Which kinds of parts the filled values contain, by the rows that contain them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PartTally {
    counts: Vec<PartCount>,
    filled_rows: usize,
    total_parts: usize,
}

impl PartTally {
    pub const RARE_SHARE: f64 = 0.05;

    pub fn of(values: &[String]) -> Self {
        let mut counts: BTreeMap<PartKind, PartCount> = BTreeMap::new();
        let (mut filled_rows, mut total_parts) = (0, 0);
        for value in values.iter().filter(|value| is_filled(value)) {
            filled_rows += 1;
            let parts = Part::scan(value);
            total_parts += parts.len();
            let mut kinds: Vec<PartKind> = parts.iter().map(|part| part.kind).collect();
            for &kind in &kinds {
                Self::entry(&mut counts, kind).occurrences += 1;
            }
            kinds.sort_unstable();
            kinds.dedup();
            for kind in kinds {
                Self::entry(&mut counts, kind).rows += 1;
            }
        }
        let mut counts: Vec<PartCount> = counts.into_values().collect();
        counts.sort_by_key(|count| std::cmp::Reverse(count.rows));
        Self {
            counts,
            filled_rows,
            total_parts,
        }
    }

    fn entry(counts: &mut BTreeMap<PartKind, PartCount>, kind: PartKind) -> &mut PartCount {
        counts.entry(kind).or_insert(PartCount {
            kind,
            rows: 0,
            occurrences: 0,
        })
    }

    pub fn counts(&self) -> &[PartCount] {
        &self.counts
    }

    pub fn share(&self, count: &PartCount) -> f64 {
        crate::share(count.rows, self.filled_rows)
    }

    pub fn is_rare(&self, count: &PartCount) -> bool {
        self.share(count) < Self::RARE_SHARE
    }

    pub fn parts_per_value(&self) -> f64 {
        crate::share(self.total_parts, self.filled_rows)
    }

    pub fn has_findings(&self) -> bool {
        self.counts.iter().any(|count| self.is_rare(count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(value: &str) -> Vec<(PartKind, &str)> {
        Part::scan(value)
            .into_iter()
            .map(|part| (part.kind, &value[part.span]))
            .collect()
    }

    #[test]
    fn parts_are_judged_by_their_characters() {
        assert_eq!(
            kinds("Gerät 16GB, 1234567 i5-1335U 12,50 € (neu, ovp)"),
            [
                (PartKind::Word, "Gerät"),
                (PartKind::NumberWithSuffix, "16GB"),
                (PartKind::Number { digits: 7 }, "1234567"),
                (PartKind::Code, "i5-1335U"),
                (PartKind::SeparatedNumber, "12,50"),
                (PartKind::Symbols, "€"),
                (PartKind::Bracketed, "(neu, ovp)"),
            ]
        );
    }

    #[test]
    fn an_unclosed_bracket_is_no_bracketed_part() {
        assert_eq!(
            kinds("a (b"),
            [(PartKind::Word, "a"), (PartKind::Word, "b")]
        );
    }

    #[test]
    fn rare_kinds_are_those_in_few_rows() {
        let mut values = vec!["Wort Wort".to_string(); 99];
        values.push("Wort 42".to_string());
        let tally = PartTally::of(&values);
        let number = tally
            .counts()
            .iter()
            .find(|count| count.kind == PartKind::Number { digits: 2 })
            .expect("a number");
        assert!(tally.is_rare(number));
        assert!(tally.has_findings());
        assert_eq!(tally.counts()[0].occurrences, 199);
        assert!((tally.parts_per_value() - 2.0).abs() < 1e-9);
    }
}
