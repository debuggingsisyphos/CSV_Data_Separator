use crate::error::{Result, SplitterError};
use crate::identity::StepId;
use crate::normalize::{FileFingerprint, NormalizationChain, NormalizedValue};
use crate::proposal::RowTally;
use crate::recipe::{InputSettings, Recipe};
use crate::row_reading::{ReadRow, SourcedStep, StepSource};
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
    /// The column the step reads holds no text in the row, so there was nothing to look in.
    SourceEmpty,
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
            Self::SourceEmpty => "source_empty",
        }
    }

    pub fn has_value(self) -> bool {
        matches!(self, Self::Matched | Self::Unmapped | Self::Corrected)
    }

    pub fn needs_attention(self) -> bool {
        matches!(
            self,
            Self::Ambiguous | Self::OutOfRange | Self::Unrecognized | Self::Unmapped
        )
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

    /// The value the step writes, as other steps read it.
    pub(crate) fn written_text(&self) -> Option<&str> {
        self.field
            .as_ref()
            .filter(|field| field.status.has_value() && !field.value.trim().is_empty())
            .map(|field| field.value.as_str())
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
    steps: Vec<SourcedStep>,
    /// The places of the steps, each after the step whose column it reads.
    reading_order: Vec<usize>,
    /// The texts the steps read, each once, the input column first.
    sources: Vec<StepSource>,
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
    /// The place of the input column among the sources.
    pub(crate) const INPUT_SOURCE: usize = 0;

    pub fn new(recipe: &Recipe, base_dir: &Path) -> Result<Self> {
        let place_of = |id: &StepId| recipe.order.iter().position(|ordered| ordered == id);
        let reading_order = recipe
            .steps_in_reading_order()?
            .into_iter()
            .filter_map(place_of)
            .collect();
        let mut compiled = Self {
            input: recipe.input.clone(),
            steps: Vec::with_capacity(recipe.steps.len()),
            reading_order,
            sources: vec![StepSource::Input],
            tokenizer: Tokenizer::default(),
            map_files: Vec::new(),
        };
        for (_, step) in recipe.ordered_steps() {
            let source = recipe
                .extracting_step(step.source())
                .filter(|_| !recipe.reads_input(step))
                .and_then(place_of)
                .map_or(StepSource::Input, StepSource::Extracted);
            if !compiled.sources.contains(&source) {
                compiled.sources.push(source);
            }
            let step = CompiledStep::new(step, base_dir)?;
            compiled.map_files.extend_from_slice(step.map_files());
            compiled.steps.push(SourcedStep { step, source });
        }
        Ok(compiled)
    }

    /// A step beside the recipe, reading the column it names.
    pub(crate) fn sourced(&self, step: &Step, base_dir: &Path) -> Result<SourcedStep> {
        Ok(SourcedStep {
            source: self.source_named(step.source())?,
            step: CompiledStep::new(step, base_dir)?,
        })
    }

    pub(crate) fn source_named(&self, column: &str) -> Result<StepSource> {
        if column == self.input.column {
            return Ok(StepSource::Input);
        }
        self.extracted_columns()
            .find(|(name, _)| *name == column)
            .map(|(_, source)| source)
            .ok_or_else(|| {
                SplitterError::decision(format!("no rule before this one writes '{column}'"))
            })
    }

    /// The columns of text the steps write, which other steps can read.
    pub(crate) fn extracted_columns(&self) -> impl Iterator<Item = (&str, StepSource)> {
        self.steps
            .iter()
            .enumerate()
            .filter_map(|(place, step)| match &step.step {
                CompiledStep::Value(value) => {
                    Some((value.name.as_str(), StepSource::Extracted(place)))
                }
                CompiledStep::Flag(_) | CompiledStep::Noise(_) => None,
            })
    }

    pub(crate) fn steps(&self) -> &[SourcedStep] {
        &self.steps
    }

    pub(crate) fn reading_order(&self) -> &[usize] {
        &self.reading_order
    }

    pub(crate) fn sources(&self) -> &[StepSource] {
        &self.sources
    }

    /// The places of the output columns whose steps read this source.
    pub(crate) fn columns_reading(&self, source: StepSource) -> impl Iterator<Item = usize> + '_ {
        self.steps
            .iter()
            .filter(|step| step.step.output_column().is_some())
            .enumerate()
            .filter(move |(_, step)| step.source == source)
            .map(|(column, _)| column)
    }

    /// The place among the output columns of the column a step writes, if it writes one.
    pub(crate) fn column_place(&self, step: usize) -> Option<usize> {
        self.steps[step].step.output_column()?;
        let columns_before = self.steps[..step]
            .iter()
            .filter(|before| before.step.output_column().is_some());
        Some(columns_before.count())
    }

    pub fn output_columns(&self) -> Vec<&str> {
        self.steps
            .iter()
            .filter_map(|step| step.step.output_column())
            .collect()
    }

    pub fn map_files(&self) -> &[FileFingerprint] {
        &self.map_files
    }

    pub fn tokenizer(&self) -> &Tokenizer {
        &self.tokenizer
    }

    /// The text of a cell, already read with the recipe's input settings, that steps take.
    pub fn covered_spans(&self, cell: &str) -> Vec<Span> {
        self.read(cell).covered(StepSource::Input)
    }

    /// Every step's work on a cell already read with the recipe's input settings.
    pub(crate) fn read<'a>(&'a self, cell: &'a str) -> ReadRow<'a> {
        ReadRow::of(cell, self)
    }

    pub fn split(&self, cell: &str) -> SplitRow {
        self.read(&self.input.read_cell(cell)).split()
    }
}

/// Pairs of output columns (by their place) whose steps took some of the same text in a row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SharedClaims(pub Vec<(usize, usize)>);

impl SharedClaims {
    /// Adds the pairs among columns whose steps read the same text.
    pub(crate) fn add_among(&mut self, claims: &[(usize, Vec<Span>)]) {
        for (position, (first, first_spans)) in claims.iter().enumerate() {
            for (second, second_spans) in &claims[position + 1..] {
                if Self::overlap(first_spans, second_spans) {
                    self.0.push((*first, *second));
                }
            }
        }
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

    /// The outcome where the column the step reads holds no text: whether something is
    /// mentioned is unknown there, so a yes/no column says neither.
    pub(crate) fn extract_nothing(&self) -> StepExtraction {
        let missing_value = match self {
            Self::Value(step) => Some(step.missing_value.as_str()),
            Self::Flag(_) => Some(""),
            Self::Noise(_) => None,
        };
        let field =
            missing_value.map(|value| FieldOutcome::missing(value, FieldStatus::SourceEmpty));
        StepExtraction::of_matches(field, Vec::new())
    }

    /// The step's field once it is known what all steps reading the same text took from it.
    pub(crate) fn settled_field(
        &self,
        extraction: &StepExtraction,
        covered: &[Span],
        residual: &TextSignature,
    ) -> Option<FieldOutcome> {
        let field = extraction.field.clone()?;
        let rejected_text_is_claimed = extraction
            .rejected_by_range
            .iter()
            .all(|span| span.lies_within_any(covered));
        let field = match field.status {
            FieldStatus::OutOfRange if rejected_text_is_claimed => FieldOutcome {
                status: FieldStatus::NotMentioned,
                ..field
            },
            _ => field,
        };
        Some(self.refine_with_residual(field, residual))
    }

    pub(crate) fn output_column(&self) -> Option<&str> {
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
