use crate::proposal::RowTally;
use crate::text::{Run, RunKind, Token};
use std::collections::{BTreeMap, BTreeSet};

const NUMBER_PATTERN: &str = r"\d+(?:[.,]\d+)*";
const LETTERS_PATTERN: &str = r"\p{L}+";
const OPTIONAL_LETTERS_PATTERN: &str = r"\p{L}*";
const OPTIONAL_SPACE_PATTERN: &str = r"\s?";
const LOOSE_SPACE_PATTERN: &str = r"\s*";
pub const NAME_SEPARATOR: &str = "_";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShapeElement {
    Number,
    Letters,
    OptionalLetters,
    Literal(String),
    Symbol(String),
}

impl ShapeElement {
    fn pattern(&self) -> String {
        match self {
            Self::Number => NUMBER_PATTERN.to_string(),
            Self::Letters => LETTERS_PATTERN.to_string(),
            Self::OptionalLetters => OPTIONAL_LETTERS_PATTERN.to_string(),
            Self::Literal(text) | Self::Symbol(text) => regex::escape(text),
        }
    }

    fn compact_label(&self) -> &str {
        match self {
            Self::Number => "9",
            Self::Letters | Self::OptionalLetters => "a",
            Self::Literal(text) | Self::Symbol(text) => text,
        }
    }

    fn label(&self) -> &str {
        match self {
            Self::Number => "[number]",
            Self::Letters => "[letters]",
            Self::OptionalLetters => "[letters?]",
            Self::Literal(text) | Self::Symbol(text) => text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Shape(Vec<ShapeElement>);

impl Shape {
    pub fn generic(text: &str) -> Self {
        Self::build(text, |_| None)
    }

    pub fn anchored(text: &str, anchors: &Anchors) -> Self {
        Self::build(text, |letters| anchors.canonical(letters))
    }

    fn build(text: &str, literal_for: impl Fn(&str) -> Option<String>) -> Self {
        let elements = Run::scan(text)
            .into_iter()
            .filter_map(|run| match run.kind {
                RunKind::Number => Some(ShapeElement::Number),
                RunKind::Letters => {
                    Some(literal_for(run.text).map_or(ShapeElement::Letters, ShapeElement::Literal))
                }
                RunKind::Symbol => Some(ShapeElement::Symbol(run.text.to_string())),
                RunKind::Space => None,
            })
            .collect();
        Self(elements)
    }

    pub fn contains_number(&self) -> bool {
        self.0.contains(&ShapeElement::Number)
    }

    pub fn ends_with_number(&self) -> bool {
        self.0.last() == Some(&ShapeElement::Number)
    }

    pub fn with_trailing(&self, element: ShapeElement) -> Self {
        let mut elements = self.0.clone();
        elements.push(element);
        Self(elements)
    }

    fn is_number_with_unit(&self) -> bool {
        matches!(
            self.0.as_slice(),
            [
                ShapeElement::Number,
                ShapeElement::Literal(_) | ShapeElement::Symbol(_)
            ]
        )
    }

    pub fn unit_name(&self) -> Option<String> {
        let units: Vec<&str> = self
            .0
            .iter()
            .filter_map(|element| match element {
                ShapeElement::Literal(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        (!units.is_empty()).then(|| units.join(NAME_SEPARATOR))
    }

    pub fn regex_body(&self) -> String {
        if self.is_number_with_unit() {
            return format!(
                "({}){OPTIONAL_SPACE_PATTERN}{}",
                self.0[0].pattern(),
                self.0[1].pattern()
            );
        }
        format!(
            "({})",
            self.joined(ShapeElement::pattern, OPTIONAL_SPACE_PATTERN)
        )
    }

    /// A pattern for a whole value of this shape, with any spaces between its elements.
    pub fn value_pattern(&self) -> String {
        let elements: Vec<String> = self.0.iter().map(ShapeElement::pattern).collect();
        elements.join(LOOSE_SPACE_PATTERN)
    }

    /// Digit runs as 9 and letter runs as a, for showing many shapes side by side.
    pub fn compact_display(&self) -> String {
        let labels: Vec<&str> = self.0.iter().map(ShapeElement::compact_label).collect();
        labels.join(" ")
    }

    pub fn display(&self) -> String {
        self.joined(|element| element.label().to_string(), " ")
    }

    fn joined(&self, render: impl Fn(&ShapeElement) -> String, unit_gap: &str) -> String {
        let mut text = String::new();
        for (index, element) in self.0.iter().enumerate() {
            let follows_number = index > 0 && self.0[index - 1] == ShapeElement::Number;
            if follows_number && matches!(element, ShapeElement::Literal(_)) {
                text.push_str(unit_gap);
            }
            text.push_str(&render(element));
        }
        text
    }
}

#[derive(Debug, Clone, Default)]
pub struct Spellings<'a> {
    counts: BTreeMap<String, BTreeMap<&'a str, usize>>,
}

impl<'a> Spellings<'a> {
    pub fn add(&mut self, folded: &str, spelling: &'a str) {
        if !self.counts.contains_key(folded) {
            self.counts.insert(folded.to_string(), BTreeMap::new());
        }
        if let Some(spellings) = self.counts.get_mut(folded) {
            *spellings.entry(spelling).or_default() += 1;
        }
    }

    pub fn canonical(&self, folded: &str) -> Option<String> {
        let spellings = self.counts.get(folded)?;
        let most_frequent = spellings.values().max()?;
        spellings
            .iter()
            .find(|(_, count)| *count == most_frequent)
            .map(|(spelling, _)| spelling.to_string())
    }
}

#[derive(Debug, Clone, Default)]
pub struct Anchors {
    canonical_by_folded: BTreeMap<String, String>,
}

impl Anchors {
    pub fn collect(rows: &[Vec<Token>], min_support: usize) -> Self {
        let mut spellings = Spellings::default();
        let mut rows_by_word = RowTally::default();
        for tokens in rows {
            let words: Vec<String> = tokens
                .iter()
                .flat_map(|token| Run::scan(&token.text))
                .filter(|run| run.kind == RunKind::Letters)
                .map(|run| {
                    let folded = run.text.to_lowercase();
                    spellings.add(&folded, run.text);
                    folded
                })
                .collect();
            rows_by_word.count_row(words.iter().map(String::as_str));
        }
        let canonical_by_folded = rows_by_word
            .counts()
            .filter(|&(_, rows)| rows >= min_support)
            .filter_map(|(folded, _)| Some((folded.to_string(), spellings.canonical(folded)?)))
            .collect();
        Self {
            canonical_by_folded,
        }
    }

    pub fn canonical(&self, letters: &str) -> Option<String> {
        self.canonical_by_folded
            .get(&letters.to_lowercase())
            .cloned()
    }
}

#[derive(Debug, Clone, Default)]
pub struct UnitSuffixes {
    units: BTreeSet<String>,
}

impl UnitSuffixes {
    const MAX_UNIT_LENGTH: usize = 5;
    const MIN_FOLLOW_SHARE: f64 = 0.8;

    pub fn learn(cells: &[String], rows: &[Vec<Token>], min_support: usize) -> Self {
        let mut occurrences: BTreeMap<String, usize> = BTreeMap::new();
        let mut after_number: BTreeMap<String, usize> = BTreeMap::new();
        for (cell, tokens) in cells.iter().zip(rows) {
            for (index, token) in tokens.iter().enumerate() {
                if !Self::could_be_unit(token) {
                    continue;
                }
                *occurrences.entry(token.folded()).or_default() += 1;
                let follows_number =
                    index > 0 && Self::is_attached_number(cell, &tokens[index - 1], token);
                if follows_number {
                    *after_number.entry(token.folded()).or_default() += 1;
                }
            }
        }
        let units = after_number
            .into_iter()
            .filter(|(unit, following)| {
                let total = occurrences[unit];
                *following >= min_support
                    && *following as f64 >= Self::MIN_FOLLOW_SHARE * total as f64
            })
            .map(|(unit, _)| unit)
            .collect();
        Self { units }
    }

    fn could_be_unit(token: &Token) -> bool {
        token.is_word() && token.text.chars().count() <= Self::MAX_UNIT_LENGTH
    }

    fn is_attached_number(cell: &str, previous: &Token, token: &Token) -> bool {
        previous.is_number()
            && cell[previous.span.end..token.span.start]
                .chars()
                .all(char::is_whitespace)
    }

    pub fn units(&self) -> impl Iterator<Item = &String> {
        self.units.iter()
    }

    pub fn merge(&self, cell: &str, tokens: Vec<Token>) -> Vec<Token> {
        let mut merged: Vec<Token> = Vec::with_capacity(tokens.len());
        for token in tokens {
            let joins_previous = merged.last().is_some_and(|previous| {
                self.units.contains(&token.folded())
                    && Self::is_attached_number(cell, previous, &token)
            });
            match merged.last_mut() {
                Some(previous) if joins_previous => {
                    previous.span.end = token.span.end;
                    previous.text = cell[previous.span.clone()].to_string();
                }
                _ => merged.push(token),
            }
        }
        merged
    }
}
