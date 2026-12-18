use crate::error::{Result, SplitterError};
use crate::spelling::{Speller, TypoTolerance};
use crate::text::{Span, SpanRelations};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

const WHOLE_MATCH_GROUP: usize = 0;
const FIRST_CAPTURE_GROUP: usize = 1;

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

    pub fn token_pattern(body: &str) -> String {
        format!(r"(?i)\b{{start-half}}{body}\b{{end-half}}")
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

    fn canonical(&self, text: &str) -> String {
        self.canonical_by_folded
            .get(&text.to_lowercase())
            .cloned()
            .unwrap_or_else(|| text.to_string())
    }
}
