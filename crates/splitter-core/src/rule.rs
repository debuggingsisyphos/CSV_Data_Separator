use crate::error::{Result, SplitterError};
use crate::spelling::{Speller, TypoTolerance};
use crate::text::{Span, SpanRelations};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

const WHOLE_MATCH_GROUP: usize = 0;
const FIRST_CAPTURE_GROUP: usize = 1;
const TOKEN_START: &str = r"(?i)\b{start-half}";
const TOKEN_END: &str = r"\b{end-half}";

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RuleDefinition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "TypoTolerance::is_off")]
    pub typos: TypoTolerance,
    /// Other spellings of values, confirmed by a person: written text → value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub aliases: BTreeMap<String, String>,
    /// Words a person declared to be no misspelling of a value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_typo: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unless: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<usize>,
}

impl RuleDefinition {
    pub fn pattern(pattern: impl Into<String>) -> Self {
        Self {
            pattern: Some(pattern.into()),
            ..Self::default()
        }
    }

    pub fn vocabulary(values: Vec<String>) -> Self {
        Self {
            values: Some(values),
            ..Self::default()
        }
    }

    /// A vocabulary that also takes misspellings of its values, as new category steps do.
    pub fn typo_tolerant_vocabulary(values: Vec<String>) -> Self {
        Self {
            typos: TypoTolerance::Auto,
            ..Self::vocabulary(values)
        }
    }

    /// Whether the rule has neither a pattern nor values yet.
    pub fn is_blank(&self) -> bool {
        self.pattern.is_none() && self.values.is_none()
    }

    pub fn tolerates_typos(&self) -> bool {
        self.values.is_some() && self.typos == TypoTolerance::Auto
    }

    pub fn with_unless(mut self, unless: Option<String>) -> Self {
        self.unless = unless;
        self
    }

    /// The rule after its regex was edited by hand. A list of values stays one as long as the
    /// regex is only a list of words, so that it keeps correcting misspellings.
    pub(crate) fn with_edited_pattern(&self, pattern: &str) -> Self {
        let words = self
            .values
            .as_ref()
            .and_then(|_| Vocabulary::words_in(pattern));
        match words {
            Some(words) => self.with_words(words),
            None => Self::pattern(pattern).with_unless(self.unless.clone()),
        }
    }

    /// The rule with these words as its list. A confirmed spelling among them keeps standing
    /// for its value; one that was taken out is no longer read as that value.
    fn with_words(&self, words: Vec<String>) -> Self {
        let known = self.values.as_deref().unwrap_or_default();
        let is_kept = |value: &String| words.contains(value);
        let (aliases, dropped): (BTreeMap<_, _>, BTreeMap<_, _>) = self
            .aliases
            .clone()
            .into_iter()
            .filter(|(_, value)| is_kept(value))
            .partition(|(written, _)| is_kept(written));
        let mut not_typo = self.not_typo.clone();
        not_typo.extend(dropped.into_keys());
        let added = words
            .iter()
            .filter(|word| !known.contains(word) && !aliases.contains_key(*word));
        Self {
            values: Some(
                known
                    .iter()
                    .filter(|value| is_kept(value))
                    .chain(added)
                    .cloned()
                    .collect(),
            ),
            aliases,
            not_typo,
            ..self.clone()
        }
    }

    pub fn token_pattern(body: &str) -> String {
        format!("{TOKEN_START}{body}{TOKEN_END}")
    }

    pub fn literal_token_pattern(literal: &str) -> String {
        Self::token_pattern(&regex::escape(literal))
    }

    pub fn describe(&self) -> String {
        match (&self.pattern, &self.values) {
            (Some(pattern), _) => pattern.clone(),
            (None, Some(values)) => values.join(" | "),
            (None, None) => String::new(),
        }
    }

    pub fn content_key(&self) -> String {
        let unless = self.unless.as_deref().unwrap_or_default();
        match (&self.pattern, &self.values) {
            (Some(pattern), _) => format!("pattern:{pattern}\nunless:{unless}"),
            (None, Some(values)) => format!("values:{}\nunless:{unless}", values.join("\n")),
            (None, None) => format!("unless:{unless}"),
        }
    }

    pub fn effective_pattern(&self) -> Result<String> {
        Ok(self.pattern_and_vocabulary()?.0)
    }

    fn pattern_and_vocabulary(&self) -> Result<(String, Option<Vocabulary>)> {
        match (&self.pattern, &self.values) {
            (Some(pattern), None) => Ok((pattern.clone(), None)),
            (None, Some(values)) => {
                let vocabulary = Vocabulary::new(values, &self.aliases)?;
                Ok((vocabulary.pattern(), Some(vocabulary)))
            }
            _ => Err(SplitterError::InvalidRecipe(
                "a rule needs exactly one of `pattern` or `values`".to_string(),
            )),
        }
    }

    pub fn compile(&self) -> Result<CompiledRule> {
        let (pattern, vocabulary) = self.pattern_and_vocabulary()?;
        let regex = compile_regex(&pattern)?;
        let exclusion = self.unless.as_deref().map(compile_regex).transpose()?;
        let value_group = self
            .group
            .unwrap_or(if regex.captures_len() > FIRST_CAPTURE_GROUP {
                FIRST_CAPTURE_GROUP
            } else {
                WHOLE_MATCH_GROUP
            });
        if value_group >= regex.captures_len() {
            return Err(SplitterError::invalid_pattern(
                &pattern,
                format!("the pattern has no capture group {value_group}"),
            ));
        }
        let speller = match &self.values {
            Some(values) if self.tolerates_typos() => Some(Speller::new(values, &self.not_typo)),
            _ => None,
        };
        Ok(CompiledRule {
            regex,
            exclusion,
            value_group,
            vocabulary,
            speller,
        })
    }
}

pub fn compile_regex(pattern: &str) -> Result<Regex> {
    Regex::new(pattern).map_err(|error| SplitterError::invalid_pattern(pattern, error))
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuleMatch {
    pub span: Span,
    pub value: String,
    /// The text is a misspelling of the value.
    pub corrected: bool,
}

#[derive(Debug, Clone)]
pub struct CompiledRule {
    regex: Regex,
    exclusion: Option<Regex>,
    value_group: usize,
    vocabulary: Option<Vocabulary>,
    speller: Option<Speller>,
}

impl CompiledRule {
    pub fn find(&self, cell: &str) -> Vec<RuleMatch> {
        let excluded: Vec<Span> = self
            .exclusion
            .iter()
            .flat_map(|exclusion| exclusion.find_iter(cell).map(|found| found.range()))
            .collect();
        let mut matches = self.exact_matches(cell, &excluded);
        if let Some(speller) = &self.speller {
            let taken: Vec<Span> = matches
                .iter()
                .map(|found| found.span.clone())
                .chain(excluded)
                .collect();
            matches.extend(
                speller
                    .corrections(cell, &taken)
                    .into_iter()
                    .map(|correction| RuleMatch {
                        span: correction.span,
                        value: correction.value,
                        corrected: true,
                    }),
            );
            matches.sort_by_key(|found| found.span.start);
        }
        matches
    }

    fn exact_matches(&self, cell: &str, excluded: &[Span]) -> Vec<RuleMatch> {
        self.regex
            .captures_iter(cell)
            .filter_map(|captures| {
                let whole = captures.get(WHOLE_MATCH_GROUP)?;
                let span = whole.range();
                let is_excluded = excluded.iter().any(|exclusion| span.overlaps(exclusion));
                if span.is_empty() || is_excluded {
                    return None;
                }
                let text = captures
                    .get(self.value_group)
                    .map_or("", |group| group.as_str());
                let value = match &self.vocabulary {
                    Some(vocabulary) => vocabulary.canonical(text),
                    None => text.to_string(),
                };
                Some(RuleMatch {
                    span,
                    value,
                    corrected: false,
                })
            })
            .collect()
    }
}

/// The spellings a category step takes, each with the value it stands for.
#[derive(Debug, Clone)]
struct Vocabulary {
    spellings: Vec<String>,
    canonical_by_folded: BTreeMap<String, String>,
}

impl Vocabulary {
    /// Characters that mean something else than themselves outside a set.
    const REGEX_SIGNS: &str = ".+*?()[]{}^$";
    /// `\<` and `\>` stand for the edges of a word.
    const WORD_EDGE_ESCAPES: [char; 2] = ['<', '>'];

    fn new(values: &[String], aliases: &BTreeMap<String, String>) -> Result<Self> {
        let mut vocabulary = Self {
            spellings: Vec::new(),
            canonical_by_folded: BTreeMap::new(),
        };
        for value in values {
            vocabulary.add(value, value);
        }
        if vocabulary.spellings.is_empty() {
            return Err(SplitterError::InvalidRecipe(
                "`values` must contain at least one entry".to_string(),
            ));
        }
        for (written, value) in aliases {
            vocabulary.add(written, value);
        }
        Ok(vocabulary)
    }

    fn add(&mut self, written: &str, value: &str) {
        if written.trim().is_empty() {
            return;
        }
        if let Entry::Vacant(entry) = self.canonical_by_folded.entry(written.to_lowercase()) {
            entry.insert(value.to_string());
            self.spellings.push(written.to_string());
        }
    }

    fn pattern(&self) -> String {
        let mut spellings: Vec<&String> = self.spellings.iter().collect();
        spellings.sort_by(|first, second| {
            second
                .chars()
                .count()
                .cmp(&first.chars().count())
                .then_with(|| first.cmp(second))
        });
        let alternatives: Vec<String> = spellings
            .iter()
            .map(|spelling| regex::escape(spelling))
            .collect();
        RuleDefinition::token_pattern(&format!("({})", alternatives.join("|")))
    }

    /// The words of a regex written as `pattern` writes it, or nothing if it is more than a
    /// list of words. Empty places, as a deleted word leaves them, are passed over.
    fn words_in(pattern: &str) -> Option<Vec<String>> {
        let list = pattern
            .trim()
            .strip_prefix(TOKEN_START)?
            .strip_suffix(TOKEN_END)?
            .strip_prefix('(')?
            .strip_suffix(')')?;
        let mut words = vec![String::new()];
        let mut characters = list.chars();
        while let Some(character) = characters.next() {
            let literal = match character {
                '|' => {
                    words.push(String::new());
                    continue;
                }
                '\\' => characters.next().filter(|escaped| {
                    !escaped.is_alphanumeric() && !Self::WORD_EDGE_ESCAPES.contains(escaped)
                })?,
                _ if Self::REGEX_SIGNS.contains(character) => return None,
                _ => character,
            };
            words.last_mut()?.push(literal);
        }
        words.retain(|word| !word.trim().is_empty());
        (!words.is_empty()).then_some(words)
    }

    fn canonical(&self, text: &str) -> String {
        self.canonical_by_folded
            .get(&text.to_lowercase())
            .cloned()
            .unwrap_or_else(|| text.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    fn sorted(mut words: Vec<String>) -> Vec<String> {
        words.sort();
        words
    }

    #[test]
    fn the_words_of_a_list_are_read_back_from_its_regex() {
        let values = words(&[
            "Pumpe",
            "C++ (neu)",
            "A|B",
            r"D\E",
            "i7-12700K",
            "#1 & 2~",
            "Öl",
        ]);
        let pattern = RuleDefinition::vocabulary(values.clone())
            .effective_pattern()
            .unwrap();
        assert_eq!(
            sorted(Vocabulary::words_in(&pattern).unwrap()),
            sorted(values)
        );
    }

    #[test]
    fn places_of_deleted_words_are_passed_over() {
        for list in ["(|Motor|Pumpe)", "(Motor||Pumpe)", "(Motor|Pumpe|)"] {
            let pattern = RuleDefinition::token_pattern(list);
            assert_eq!(
                Vocabulary::words_in(&pattern),
                Some(words(&["Motor", "Pumpe"]))
            );
        }
    }

    #[test]
    fn a_regex_that_says_more_is_no_list_of_words() {
        for body in [
            r"(Motor\d+|Pumpe)",
            "(Motor(en)?|Pumpe)",
            "(Pump.)",
            r"(\<Motor)",
            "(?:Motor|Pumpe)",
            "(Motor)|(Pumpe)",
            "()",
        ] {
            let pattern = RuleDefinition::token_pattern(body);
            assert_eq!(Vocabulary::words_in(&pattern), None, "{body}");
        }
        assert_eq!(Vocabulary::words_in("(Motor|Pumpe)"), None);
    }

    #[test]
    fn confirmed_spellings_follow_the_words_that_stay() {
        let spelled = |written: &str, value: &str| (written.to_string(), value.to_string());
        let rule = RuleDefinition {
            aliases: BTreeMap::from([
                spelled("Mtor", "Motor"),
                spelled("Mootr", "Motor"),
                spelled("Pumpr", "Pumpe"),
            ]),
            ..RuleDefinition::typo_tolerant_vocabulary(words(&["Pumpe", "Motor"]))
        };
        let edited =
            rule.with_edited_pattern(&RuleDefinition::token_pattern("(Mtor|Motor|Ventil)"));
        assert_eq!(edited.values, Some(words(&["Motor", "Ventil"])));
        assert_eq!(edited.aliases, BTreeMap::from([spelled("Mtor", "Motor")]));
        assert_eq!(edited.not_typo, ["Mootr"]);
        assert!(edited.tolerates_typos());
    }
}
