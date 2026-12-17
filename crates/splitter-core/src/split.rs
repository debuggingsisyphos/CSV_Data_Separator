use crate::error::Result;
use crate::normalize::{FileFingerprint, NormalizationChain, NormalizedValue};
use crate::proposal::RowTally;
use crate::recipe::{InputSettings, Recipe};
use crate::rule::{CompiledRule, RuleMatch};
use crate::step::{FlagExtraction, OnMultiple, Step, ValueExtraction, ValueRange};
use crate::text::{Span, SpanRelations, TextSignature, Tokenizer};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldStatus {
    Matched,
    NotMentioned,
    Ambiguous,
    OutOfRange,
    #[serde(rename = "unrecognized?")]
    Unrecognized,
    Unmapped,
    /// Found as a misspelling of a vocabulary value.
    Corrected,
}

impl FieldStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Matched => "matched",
            Self::NotMentioned => "not_mentioned",
            Self::Ambiguous => "ambiguous",
            Self::OutOfRange => "out_of_range",
            Self::Unrecognized => "unrecognized?",
            Self::Unmapped => "unmapped",
            Self::Corrected => "corrected",
        }
    }

    pub fn has_value(self) -> bool {
        matches!(self, Self::Matched | Self::Unmapped | Self::Corrected)
    }

    pub fn needs_attention(self) -> bool {
        !matches!(self, Self::Matched | Self::NotMentioned | Self::Corrected)
    }

    /// Statuses a person may want to look at: the status column and the report's examples name
    /// them, but only those needing attention are warnings.
    pub fn is_worth_a_look(self) -> bool {
        self.needs_attention() || self == Self::Corrected
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldOutcome {
    pub value: String,
    pub status: FieldStatus,
}

/// A value taken from a cell, and whether its text was a misspelling.
struct FoundValue {
    value: NormalizedValue,
    corrected: bool,
}

impl FoundValue {
    /// One entry per value, in the order first found; a repeat passes its flags on to it.
    fn distinct(found: Vec<Self>) -> Vec<Self> {
        let mut distinct: Vec<Self> = Vec::with_capacity(found.len());
        for value in found {
            match distinct
                .iter_mut()
                .find(|known| known.value.text == value.value.text)
            {
                Some(known) => {
                    known.corrected |= value.corrected;
                    known.value.unmapped |= value.value.unmapped;
                }
                None => distinct.push(value),
            }
        }
        distinct
    }
}

impl FieldOutcome {
    /// Several different values were found and none was written.
    pub fn is_ambiguous(&self) -> bool {
        self.status == FieldStatus::Ambiguous
    }

    fn found(found: FoundValue) -> Self {
        let status = if found.value.unmapped {
            FieldStatus::Unmapped
        } else if found.corrected {
            FieldStatus::Corrected
        } else {
            FieldStatus::Matched
        };
        Self {
            value: found.value.text,
            status,
        }
    }

    fn missing(missing_value: &str, status: FieldStatus) -> Self {
        Self {
            value: missing_value.to_string(),
            status,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepExtraction {
    pub field: Option<FieldOutcome>,
    pub matches: Vec<RuleMatch>,
    pub rejected_by_range: Vec<Span>,
}

impl StepExtraction {
    fn of_matches(field: Option<FieldOutcome>, matches: Vec<RuleMatch>) -> Self {
        Self {
            field,
            matches,
            rejected_by_range: Vec::new(),
        }
    }

    /// The text the step takes from the cell: none when it writes no value for what it found,
    /// so that the text stays in the residual.
    pub fn covered(&self) -> impl Iterator<Item = Span> + '_ {
        let writes_nothing = self
            .field
            .as_ref()
            .is_some_and(|field| field.status == FieldStatus::Ambiguous);
        self.matches
            .iter()
            .filter(move |_| !writes_nothing)
            .map(|found| found.span.clone())
    }
}

#[derive(Debug, Clone)]
pub struct CompiledRecipe {
    input: InputSettings,
    steps: Vec<CompiledStep>,
    tokenizer: Tokenizer,
    map_files: Vec<FileFingerprint>,
}

#[derive(Debug, Clone)]
pub enum CompiledStep {
    Value(CompiledValueExtraction),
    Flag(CompiledFlagExtraction),
    Noise(CompiledRule),
}

#[derive(Debug, Clone)]
pub struct CompiledValueExtraction {
    name: String,
    rule: CompiledRule,
    on_multiple: OnMultiple,
    join_separator: String,
    normalization: NormalizationChain,
    range: Option<ValueRange>,
    missing_value: String,
    signatures: Vec<TextSignature>,
}

#[derive(Debug, Clone)]
pub struct CompiledFlagExtraction {
    name: String,
    rule: CompiledRule,
    present_value: String,
    absent_value: String,
}

impl CompiledRecipe {
    pub fn new(recipe: &Recipe, base_dir: &Path) -> Result<Self> {
        let steps = recipe
            .ordered_steps()
            .map(|(_, step)| CompiledStep::new(step, base_dir))
            .collect::<Result<Vec<_>>>()?;
        let map_files = steps
            .iter()
            .flat_map(CompiledStep::map_files)
            .cloned()
            .collect();
        Ok(Self {
            input: recipe.input.clone(),
            steps,
            tokenizer: Tokenizer::default(),
            map_files,
        })
    }

    pub fn output_columns(&self) -> Vec<&str> {
        self.steps
            .iter()
            .filter_map(CompiledStep::output_column)
            .collect()
    }

    pub fn map_files(&self) -> &[FileFingerprint] {
        &self.map_files
    }

    pub fn tokenizer(&self) -> &Tokenizer {
        &self.tokenizer
    }

    pub fn covered_spans(&self, cell: &str) -> Vec<Span> {
        self.steps
            .iter()
            .flat_map(|step| step.extract(cell).covered().collect::<Vec<_>>())
            .collect()
    }

    /// The text each output column's step takes from a cell already read with the recipe's
    /// input settings, in the order of the output columns.
    pub fn claims(&self, cell: &str) -> Vec<Vec<Span>> {
        self.steps
            .iter()
            .filter(|step| step.output_column().is_some())
            .map(|step| step.extract(cell).covered().collect())
            .collect()
    }

    pub fn split(&self, cell: &str) -> SplitRow {
        let cell = &*self.input.read_cell(cell);
        let extractions: Vec<StepExtraction> =
            self.steps.iter().map(|step| step.extract(cell)).collect();
        let covered: Vec<Span> = extractions
            .iter()
            .flat_map(StepExtraction::covered)
            .collect();
        let residual = Residual::of(cell, &covered, &self.tokenizer);
        let residual_signature = TextSignature::of(residual.text());
        let claims: Vec<Vec<Span>> = self
            .steps
            .iter()
            .zip(&extractions)
            .filter(|(step, _)| step.output_column().is_some())
            .map(|(_, extraction)| extraction.covered().collect())
            .collect();
        let fields = self
            .steps
            .iter()
            .zip(extractions)
            .filter_map(|(step, extraction)| {
                let field = extraction.field?;
                let rejected_text_is_claimed = extraction
                    .rejected_by_range
                    .iter()
                    .all(|span| span.lies_within_any(&covered));
                let field = match field.status {
                    FieldStatus::OutOfRange if rejected_text_is_claimed => FieldOutcome {
                        status: FieldStatus::NotMentioned,
                        ..field
                    },
                    _ => field,
                };
                Some(step.refine_with_residual(field, &residual_signature))
            })
            .collect();
        SplitRow {
            fields,
            residual,
            shared_claims: SharedClaims::among(&claims),
        }
    }
}

/// Pairs of output columns (by their place) whose steps took some of the same text in a row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SharedClaims(pub Vec<(usize, usize)>);

impl SharedClaims {
    fn among(claims: &[Vec<Span>]) -> Self {
        let mut pairs = Vec::new();
        for (first, first_spans) in claims.iter().enumerate() {
            for (second, second_spans) in claims.iter().enumerate().skip(first + 1) {
                if Self::overlap(first_spans, second_spans) {
                    pairs.push((first, second));
                }
            }
        }
        Self(pairs)
    }

    pub fn overlap(first: &[Span], second: &[Span]) -> bool {
        first
            .iter()
            .any(|span| second.iter().any(|other| span.overlaps(other)))
    }
}

impl CompiledStep {
    pub fn new(step: &Step, base_dir: &Path) -> Result<Self> {
        Ok(match step {
            Step::ExtractValue(step) => Self::Value(CompiledValueExtraction::new(step, base_dir)?),
            Step::ExtractFlag(step) => Self::Flag(CompiledFlagExtraction::new(step)?),
            Step::Ignore(step) => Self::Noise(step.rule.compile()?),
        })
    }

    pub fn extract(&self, cell: &str) -> StepExtraction {
        match self {
            Self::Value(step) => step.extract(cell),
            Self::Flag(step) => step.extract(cell),
            Self::Noise(rule) => StepExtraction::of_matches(None, rule.find(cell)),
        }
    }

    fn output_column(&self) -> Option<&str> {
        match self {
            Self::Value(step) => Some(&step.name),
            Self::Flag(step) => Some(&step.name),
            Self::Noise(_) => None,
        }
    }

    fn map_files(&self) -> &[FileFingerprint] {
        match self {
            Self::Value(step) => step.normalization.map_files(),
            Self::Flag(_) | Self::Noise(_) => &[],
        }
    }

    fn refine_with_residual(&self, field: FieldOutcome, residual: &TextSignature) -> FieldOutcome {
        match self {
            Self::Value(step)
                if field.status == FieldStatus::NotMentioned
                    && step
                        .signatures
                        .iter()
                        .any(|signature| signature.occurs_in(residual)) =>
            {
                FieldOutcome {
                    status: FieldStatus::Unrecognized,
                    ..field
                }
            }
            _ => field,
        }
    }
}

impl CompiledValueExtraction {
    fn new(step: &ValueExtraction, base_dir: &Path) -> Result<Self> {
        let signatures = step
            .provenance
            .stats
            .iter()
            .flat_map(|stats| stats.signatures.iter())
            .map(TextSignature::from_stored)
            .collect();
        Ok(Self {
            name: step.name.clone(),
            rule: step.rule.compile()?,
            on_multiple: step.on_multiple,
            join_separator: step.join_separator().to_string(),
            normalization: NormalizationChain::compile(&step.normalize, base_dir)?,
            range: step.range,
            missing_value: step.missing_value.clone(),
            signatures,
        })
    }

    fn extract(&self, cell: &str) -> StepExtraction {
        let mut admitted = Vec::new();
        let mut matches = Vec::new();
        let mut rejected_by_range = Vec::new();
        for found in self.rule.find(cell) {
            let value = self.normalization.normalize(&found.value);
            if self.range.is_some_and(|range| !range.admits(&value.text)) {
                rejected_by_range.push(found.span);
                continue;
            }
            matches.push(RuleMatch {
                span: found.span,
                value: value.text.clone(),
                corrected: found.corrected,
            });
            admitted.push(FoundValue {
                value,
                corrected: found.corrected,
            });
        }
        StepExtraction {
            field: Some(self.resolve(admitted, !rejected_by_range.is_empty())),
            matches,
            rejected_by_range,
        }
    }

    /// The field from the values found: only several different values are ambiguous.
    fn resolve(&self, found: Vec<FoundValue>, any_rejected: bool) -> FieldOutcome {
        let last_found = found.last().map(|last| last.value.text.clone());
        let mut values = FoundValue::distinct(found);
        match (values.len(), self.on_multiple) {
            (0, _) if any_rejected => {
                FieldOutcome::missing(&self.missing_value, FieldStatus::OutOfRange)
            }
            (0, _) => FieldOutcome::missing(&self.missing_value, FieldStatus::NotMentioned),
            (1, _) | (_, OnMultiple::First) => FieldOutcome::found(values.swap_remove(0)),
            (_, OnMultiple::Last) => {
                let last = values
                    .iter()
                    .position(|value| Some(&value.value.text) == last_found.as_ref())
                    .expect("the last value found is among the distinct ones");
                FieldOutcome::found(values.swap_remove(last))
            }
            (_, OnMultiple::Join) => FieldOutcome::found(FoundValue {
                corrected: values.iter().any(|found| found.corrected),
                value: NormalizedValue {
                    unmapped: values.iter().any(|found| found.value.unmapped),
                    text: values
                        .iter()
                        .map(|found| found.value.text.as_str())
                        .collect::<Vec<_>>()
                        .join(&self.join_separator),
                },
            }),
            (_, OnMultiple::LeaveEmpty) => {
                FieldOutcome::missing(&self.missing_value, FieldStatus::Ambiguous)
            }
        }
    }
}

impl CompiledFlagExtraction {
    fn new(step: &FlagExtraction) -> Result<Self> {
        Ok(Self {
            name: step.name.clone(),
            rule: step.rule.compile()?,
            present_value: step.present_value().to_string(),
            absent_value: step.absent_value().to_string(),
        })
    }

    fn extract(&self, cell: &str) -> StepExtraction {
        let matches = self.rule.find(cell);
        let field = if matches.is_empty() {
            FieldOutcome::missing(&self.absent_value, FieldStatus::NotMentioned)
        } else {
            FieldOutcome {
                value: self.present_value.clone(),
                status: FieldStatus::Matched,
            }
        };
        StepExtraction::of_matches(Some(field), matches)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitRow {
    pub fields: Vec<FieldOutcome>,
    pub residual: Residual,
    pub shared_claims: SharedClaims,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Residual {
    text: String,
    contiguous: bool,
}

impl Residual {
    pub fn of(cell: &str, covered: &[Span], tokenizer: &Tokenizer) -> Self {
        let mut text = String::new();
        let mut gap_pending = false;
        let mut kept: Option<Span> = None;
        for (index, character) in cell.char_indices() {
            let is_covered = covered.iter().any(|span| span.contains(&index));
            if is_covered || tokenizer.is_separator_at(cell, index) {
                gap_pending = true;
                continue;
            }
            if gap_pending && !text.is_empty() {
                text.push(' ');
            }
            gap_pending = false;
            text.push(character);
            let end = index + character.len_utf8();
            kept = Some(kept.map_or(index..end, |span| span.start..end));
        }
        let contiguous = kept.is_some_and(|kept| {
            !covered
                .iter()
                .any(|span| span.start < kept.end && kept.start < span.end)
        });
        Self { text, contiguous }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn is_contiguous(&self) -> bool {
        self.contiguous
    }

    pub(crate) fn count_tokens(&self, tally: &mut RowTally, tokenizer: &Tokenizer) {
        let tokens = tokenizer.tokenize(&self.text);
        tally.count_row(tokens.iter().map(|token| token.text.as_str()));
    }
}
