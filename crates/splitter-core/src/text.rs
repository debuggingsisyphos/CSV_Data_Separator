use std::ops::Range;

pub type Span = Range<usize>;

pub trait SpanRelations {
    fn overlaps(&self, other: &Span) -> bool;
    fn lies_within_any(&self, spans: &[Span]) -> bool;
}

impl SpanRelations for Span {
    fn overlaps(&self, other: &Span) -> bool {
        self.start < other.end && other.start < self.end
    }

    fn lies_within_any(&self, spans: &[Span]) -> bool {
        spans
            .iter()
            .any(|span| span.start <= self.start && self.end <= span.end)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub text: String,
    pub span: Span,
}

impl Token {
    pub fn is_number(&self) -> bool {
        matches!(Run::scan(&self.text).as_slice(), [run] if run.kind == RunKind::Number)
    }

    pub fn is_word(&self) -> bool {
        self.text.chars().all(char::is_alphabetic)
    }

    pub fn has_letters(&self) -> bool {
        self.text.chars().any(char::is_alphabetic)
    }

    pub fn folded(&self) -> String {
        self.text.to_lowercase()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tokenizer {
    separators: Vec<char>,
}

impl Default for Tokenizer {
    fn default() -> Self {
        Self::new(Self::DEFAULT_SEPARATORS.to_vec())
    }
}

impl Tokenizer {
    pub const DEFAULT_SEPARATORS: [char; 8] = [',', ';', '|', '/', '(', ')', '[', ']'];
    const DECIMAL_MARKS: [char; 2] = [',', '.'];

    pub fn new(separators: Vec<char>) -> Self {
        Self { separators }
    }

    pub fn is_separator_at(&self, text: &str, index: usize) -> bool {
        let Some(character) = text[index..].chars().next() else {
            return false;
        };
        if character.is_whitespace() {
            return true;
        }
        let is_decimal_mark = Self::DECIMAL_MARKS.contains(&character)
            && Self::is_between_digits(text, index, character);
        self.separators.contains(&character) && !is_decimal_mark
    }

    fn is_between_digits(text: &str, index: usize, character: char) -> bool {
        let before = text[..index].chars().next_back();
        let after = text[index + character.len_utf8()..].chars().next();
        before.is_some_and(|c| c.is_ascii_digit()) && after.is_some_and(|c| c.is_ascii_digit())
    }

    pub fn tokenize(&self, cell: &str) -> Vec<Token> {
        let mut tokens = Vec::new();
        let mut start = None;
        for (index, _) in cell.char_indices() {
            match (self.is_separator_at(cell, index), start) {
                (true, Some(token_start)) => {
                    tokens.push(Self::token(cell, token_start..index));
                    start = None;
                }
                (false, None) => start = Some(index),
                _ => {}
            }
        }
        if let Some(token_start) = start {
            tokens.push(Self::token(cell, token_start..cell.len()));
        }
        tokens
    }

    fn token(cell: &str, span: Span) -> Token {
        Token {
            text: cell[span.clone()].to_string(),
            span,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunKind {
    Number,
    Letters,
    Space,
    Symbol,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Run<'a> {
    pub kind: RunKind,
    pub text: &'a str,
}

impl<'a> Run<'a> {
    pub fn scan(text: &'a str) -> Vec<Run<'a>> {
        let characters: Vec<(usize, char)> = text.char_indices().collect();
        let mut runs = Vec::new();
        let mut position = 0;
        while position < characters.len() {
            let (start, character) = characters[position];
            let kind = Self::kind_of(character);
            position += 1;
            while position < characters.len() && Self::continues(kind, &characters, position) {
                position += 1;
            }
            let end = characters
                .get(position)
                .map_or(text.len(), |&(index, _)| index);
            runs.push(Run {
                kind,
                text: &text[start..end],
            });
        }
        runs
    }

    fn kind_of(character: char) -> RunKind {
        if character.is_ascii_digit() {
            RunKind::Number
        } else if character.is_alphabetic() {
            RunKind::Letters
        } else if character.is_whitespace() {
            RunKind::Space
        } else {
            RunKind::Symbol
        }
    }

    fn continues(kind: RunKind, characters: &[(usize, char)], position: usize) -> bool {
        let character = characters[position].1;
        match kind {
            RunKind::Symbol => false,
            RunKind::Number if Tokenizer::DECIMAL_MARKS.contains(&character) => characters
                .get(position + 1)
                .is_some_and(|&(_, next)| next.is_ascii_digit()),
            other => Self::kind_of(character) == other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextSignature(String);

impl TextSignature {
    const NUMBER_MARK: char = '#';

    pub fn of(text: &str) -> Self {
        let mut signature = String::new();
        for run in Run::scan(text) {
            match run.kind {
                RunKind::Number => signature.push(Self::NUMBER_MARK),
                RunKind::Letters => signature.push_str(&run.text.to_lowercase()),
                RunKind::Space => {}
                RunKind::Symbol => signature.push_str(run.text),
            }
        }
        Self(signature)
    }

    pub fn from_stored(signature: impl Into<String>) -> Self {
        Self(signature.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn occurs_in(&self, other: &TextSignature) -> bool {
        !self.0.is_empty() && other.0.contains(&self.0)
    }
}
