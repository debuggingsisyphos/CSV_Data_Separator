use crate::identity::{ProposalId, now_timestamp};
use crate::normalize::NormalizeOp;
use crate::profile::{Amount, DecimalMark};
use crate::rule::RuleDefinition;
use serde::{Deserialize, Serialize};

const DEFAULT_TRUE_VALUE: &str = "1";
const DEFAULT_FALSE_VALUE: &str = "0";
const DEFAULT_JOIN_SEPARATOR: &str = "|";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalKind {
    Value,
    Category,
    Flag,
}

impl ProposalKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Value => "value",
            Self::Category => "category",
            Self::Flag => "flag",
        }
    }

    pub fn step_kind(self) -> StepKind {
        match self {
            Self::Value | Self::Category => StepKind::ExtractValue,
            Self::Flag => StepKind::ExtractFlag,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StepKind {
    ExtractValue,
    ExtractFlag,
    Ignore,
}

impl StepKind {
    pub const ALL: [StepKind; 3] = [Self::ExtractValue, Self::ExtractFlag, Self::Ignore];

    pub fn label(self) -> &'static str {
        match self {
            Self::ExtractValue => "extract_value",
            Self::ExtractFlag => "extract_flag",
            Self::Ignore => "ignore",
        }
    }

    pub fn produces_column(self) -> bool {
        self != Self::Ignore
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Step {
    ExtractValue(ValueExtraction),
    ExtractFlag(FlagExtraction),
    Ignore(NoiseRemoval),
}

impl Step {
    const COMMON_KEYS: [&'static str; 11] = [
        "type", "source", "pattern", "values", "typos", "aliases", "not_typo", "unless", "group",
        "origin", "stats",
    ];
    const VALUE_KEYS: [&'static str; 6] = [
        "name",
        "on_multiple",
        "join_with",
        "normalize",
        "range",
        "missing_value",
    ];
    const FLAG_KEYS: [&'static str; 3] = ["name", "true_value", "false_value"];

    pub fn with_rule(kind: StepKind, name: &str, source: &str, rule: RuleDefinition) -> Self {
        match kind {
            StepKind::ExtractValue => Self::ExtractValue(ValueExtraction::new(name, source, rule)),
            StepKind::ExtractFlag => Self::ExtractFlag(FlagExtraction::new(name, source, rule)),
            StepKind::Ignore => Self::Ignore(NoiseRemoval {
                source: source.to_string(),
                rule,
                provenance: Provenance::default(),
            }),
        }
    }

    pub fn is_known_key(step_type: &str, key: &str) -> bool {
        let specific: &[&str] = match step_type {
            "extract_value" => &Self::VALUE_KEYS,
            "extract_flag" => &Self::FLAG_KEYS,
            _ => &[],
        };
        Self::COMMON_KEYS.contains(&key) || specific.contains(&key)
    }

    pub fn kind(&self) -> StepKind {
        match self {
            Self::ExtractValue(_) => StepKind::ExtractValue,
            Self::ExtractFlag(_) => StepKind::ExtractFlag,
            Self::Ignore(_) => StepKind::Ignore,
        }
    }

    pub fn with_missing_value(mut self, missing_value: &str) -> Self {
        if let Self::ExtractValue(extraction) = &mut self {
            extraction.missing_value = missing_value.to_string();
        }
        self
    }

    pub fn value_extraction_mut(&mut self) -> Option<&mut ValueExtraction> {
        match self {
            Self::ExtractValue(step) => Some(step),
            Self::ExtractFlag(_) | Self::Ignore(_) => None,
        }
    }

    pub fn output_column(&self) -> Option<&str> {
        match self {
            Self::ExtractValue(step) => Some(&step.name),
            Self::ExtractFlag(step) => Some(&step.name),
            Self::Ignore(_) => None,
        }
    }

    /// The column of text the step writes, which other steps can read.
    pub fn extracted_column(&self) -> Option<&str> {
        match self {
            Self::ExtractValue(step) => Some(&step.name),
            Self::ExtractFlag(_) | Self::Ignore(_) => None,
        }
    }

    /// Makes the step read another column.
    pub fn read_from(&mut self, column: &str) {
        let source = match self {
            Self::ExtractValue(step) => &mut step.source,
            Self::ExtractFlag(step) => &mut step.source,
            Self::Ignore(step) => &mut step.source,
        };
        *source = column.to_string();
    }

    pub fn source(&self) -> &str {
        match self {
            Self::ExtractValue(step) => &step.source,
            Self::ExtractFlag(step) => &step.source,
            Self::Ignore(step) => &step.source,
        }
    }

    pub fn rule(&self) -> &RuleDefinition {
        match self {
            Self::ExtractValue(step) => &step.rule,
            Self::ExtractFlag(step) => &step.rule,
            Self::Ignore(step) => &step.rule,
        }
    }

    pub fn rule_mut(&mut self) -> &mut RuleDefinition {
        match self {
            Self::ExtractValue(step) => &mut step.rule,
            Self::ExtractFlag(step) => &mut step.rule,
            Self::Ignore(step) => &mut step.rule,
        }
    }

    pub fn provenance(&self) -> &Provenance {
        match self {
            Self::ExtractValue(step) => &step.provenance,
            Self::ExtractFlag(step) => &step.provenance,
            Self::Ignore(step) => &step.provenance,
        }
    }

    pub fn provenance_mut(&mut self) -> &mut Provenance {
        match self {
            Self::ExtractValue(step) => &mut step.provenance,
            Self::ExtractFlag(step) => &mut step.provenance,
            Self::Ignore(step) => &mut step.provenance,
        }
    }

    pub fn rename(&mut self, name: &str) {
        match self {
            Self::ExtractValue(step) => step.name = name.to_string(),
            Self::ExtractFlag(step) => step.name = name.to_string(),
            Self::Ignore(_) => {}
        }
    }

    pub fn into_noise_removal(self) -> Self {
        Self::Ignore(NoiseRemoval {
            source: self.source().to_string(),
            rule: self.rule().clone(),
            provenance: self.provenance().clone(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueExtraction {
    pub name: String,
    pub source: String,
    #[serde(flatten)]
    pub rule: RuleDefinition,
    #[serde(default, skip_serializing_if = "OnMultiple::is_default")]
    pub on_multiple: OnMultiple,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_with: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub normalize: Vec<NormalizeOp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<ValueRange>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub missing_value: String,
    #[serde(flatten)]
    pub provenance: Provenance,
}

impl ValueExtraction {
    pub fn new(name: &str, source: &str, rule: RuleDefinition) -> Self {
        Self {
            name: name.to_string(),
            source: source.to_string(),
            rule,
            on_multiple: OnMultiple::default(),
            join_with: None,
            normalize: Vec::new(),
            range: None,
            missing_value: String::new(),
            provenance: Provenance::default(),
        }
    }

    pub fn join_separator(&self) -> &str {
        self.join_with.as_deref().unwrap_or(DEFAULT_JOIN_SEPARATOR)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlagExtraction {
    pub name: String,
    pub source: String,
    #[serde(flatten)]
    pub rule: RuleDefinition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub true_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub false_value: Option<String>,
    #[serde(flatten)]
    pub provenance: Provenance,
}

impl FlagExtraction {
    pub fn new(name: &str, source: &str, rule: RuleDefinition) -> Self {
        Self {
            name: name.to_string(),
            source: source.to_string(),
            rule,
            true_value: None,
            false_value: None,
            provenance: Provenance::default(),
        }
    }

    pub fn present_value(&self) -> &str {
        self.true_value.as_deref().unwrap_or(DEFAULT_TRUE_VALUE)
    }

    pub fn absent_value(&self) -> &str {
        self.false_value.as_deref().unwrap_or(DEFAULT_FALSE_VALUE)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoiseRemoval {
    pub source: String,
    #[serde(flatten)]
    pub rule: RuleDefinition,
    #[serde(flatten)]
    pub provenance: Provenance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnMultiple {
    #[default]
    #[serde(rename = "none")]
    LeaveEmpty,
    First,
    Last,
    Join,
}

impl OnMultiple {
    pub const ALL: [OnMultiple; 4] = [Self::LeaveEmpty, Self::First, Self::Last, Self::Join];

    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::LeaveEmpty => "none",
            Self::First => "first",
            Self::Last => "last",
            Self::Join => "join",
        }
    }
}

/// The plausible numbers of a value step. `decimal_mark` says how its values write numbers;
/// ranges written before it existed read them as `parse_number` does.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValueRange {
    pub min: f64,
    pub max: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimal_mark: Option<DecimalMark>,
}

impl ValueRange {
    const LOWER_PERCENTILE: f64 = 0.01;
    const UPPER_PERCENTILE: f64 = 0.99;

    pub fn between(min: f64, max: f64) -> Self {
        Self {
            min,
            max,
            decimal_mark: None,
        }
    }

    /// The range of the typical numbers among these values, read with the decimal mark most of
    /// them show.
    pub fn spanning_typical<'v>(
        values: impl IntoIterator<Item = (&'v str, usize)>,
    ) -> Option<Self> {
        let values: Vec<(&str, usize)> = values.into_iter().collect();
        let mark = DecimalMark::of_column(values.iter().map(|&(value, _)| value));
        let mut numbers: Vec<f64> = values
            .iter()
            .filter_map(|&(value, rows)| Some(vec![Amount::read(value, mark)?.value; rows]))
            .flatten()
            .collect();
        if numbers.is_empty() {
            return None;
        }
        numbers.sort_by(f64::total_cmp);
        let last_index = (numbers.len() - 1) as f64;
        let percentile = |share: f64| numbers[(last_index * share).round() as usize];
        Some(Self {
            min: percentile(Self::LOWER_PERCENTILE),
            max: percentile(Self::UPPER_PERCENTILE),
            decimal_mark: Some(mark),
        })
    }

    /// The range reading numbers the way most of these values write them, unless it already
    /// knows how.
    pub fn reading_like<'v>(self, values: impl IntoIterator<Item = &'v str>) -> Self {
        Self {
            decimal_mark: self
                .decimal_mark
                .or_else(|| Some(DecimalMark::of_column(values))),
            ..self
        }
    }

    pub fn admits(&self, text: &str) -> bool {
        self.read(text)
            .is_some_and(|number| self.min <= number && number <= self.max)
    }

    fn read(&self, text: &str) -> Option<f64> {
        match self.decimal_mark {
            Some(mark) => Amount::read(text, mark).map(|amount| amount.value),
            None => Self::parse_number(text),
        }
    }

    /// A number typed as a bound, or read by a range without a decimal mark: a comma counts as
    /// the decimal mark only when there is no point.
    pub fn parse_number(text: &str) -> Option<f64> {
        let trimmed = text.trim();
        let decimal_point = if trimmed.contains(',') && !trimmed.contains('.') {
            trimmed.replace(',', ".")
        } else {
            trimmed.to_string()
        };
        decimal_point.parse().ok()
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Provenance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<CreationStats>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub proposer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<ProposalId>,
    pub by: String,
    pub at: String,
}

impl Origin {
    pub const MANUAL_PROPOSER: &'static str = "manual";

    pub fn now(proposer: &str, proposal: Option<ProposalId>, by: &str) -> Self {
        Self {
            proposer: proposer.to_string(),
            proposal,
            by: by.to_string(),
            at: now_timestamp(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreationStats {
    pub coverage: f64,
    pub uniqueness: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signatures: Vec<String>,
}
