use crate::error::{Result, SplitterError};
use crate::text::{Span, SpanRelations};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const WHOLE_MATCH_GROUP: usize = 0;
const FIRST_CAPTURE_GROUP: usize = 1;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RuleDefinition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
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
        match (&self.pattern, &self.values) {
            (Some(pattern), _) => Ok(pattern.clone()),
            (None, Some(values)) => Ok(Vocabulary::new(values)?.pattern()),
            (None, None) => Err(SplitterError::InvalidRecipe(
                "a rule needs exactly one of `pattern` or `values`".to_string(),
            )),
        }
    }

    pub fn compile(&self) -> Result<CompiledRule> {
        let (pattern, vocabulary) = match (&self.pattern, &self.values) {
            (Some(pattern), None) => (pattern.clone(), None),
            (None, Some(values)) => {
                let vocabulary = Vocabulary::new(values)?;
                (vocabulary.pattern(), Some(vocabulary))
            }
            _ => {
                return Err(SplitterError::InvalidRecipe(
                    "a rule needs exactly one of `pattern` or `values`".to_string(),
                ));
            }
        };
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
        Ok(CompiledRule {
            regex,
            exclusion,
            value_group,
            vocabulary,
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
}

#[derive(Debug, Clone)]
pub struct CompiledRule {
    regex: Regex,
    exclusion: Option<Regex>,
    value_group: usize,
    vocabulary: Option<Vocabulary>,
}

impl CompiledRule {
    pub fn find(&self, cell: &str) -> Vec<RuleMatch> {
        let excluded: Vec<Span> = self
            .exclusion
            .iter()
            .flat_map(|exclusion| exclusion.find_iter(cell).map(|found| found.range()))
            .collect();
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
                Some(RuleMatch { span, value })
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
struct Vocabulary {
    canonical_by_folded: BTreeMap<String, String>,
}

impl Vocabulary {
    fn new(values: &[String]) -> Result<Self> {
        let mut canonical_by_folded = BTreeMap::new();
        for value in values.iter().filter(|value| !value.trim().is_empty()) {
            canonical_by_folded
                .entry(value.to_lowercase())
                .or_insert_with(|| value.clone());
        }
        if canonical_by_folded.is_empty() {
            return Err(SplitterError::InvalidRecipe(
                "`values` must contain at least one entry".to_string(),
            ));
        }
        Ok(Self {
            canonical_by_folded,
        })
    }

    fn pattern(&self) -> String {
        let mut entries: Vec<&String> = self.canonical_by_folded.values().collect();
        entries.sort_by(|first, second| {
            second
                .chars()
                .count()
                .cmp(&first.chars().count())
                .then_with(|| first.cmp(second))
        });
        let alternatives: Vec<String> = entries.iter().map(|entry| regex::escape(entry)).collect();
        RuleDefinition::token_pattern(&format!("({})", alternatives.join("|")))
    }

    fn canonical(&self, text: &str) -> String {
        self.canonical_by_folded
            .get(&text.to_lowercase())
            .cloned()
            .unwrap_or_else(|| text.to_string())
    }
}
