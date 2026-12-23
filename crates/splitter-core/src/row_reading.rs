use crate::split::{
    CompiledRecipe, CompiledStep, FieldOutcome, Residual, SharedClaims, SplitRow, StepExtraction,
};
use crate::text::{Span, TextSignature};

/// The text a step reads: the cell of the recipe's input column, or what another step, named
/// by its place in the recipe, takes from the same row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepSource {
    Input,
    Extracted(usize),
}

/// A step with the text it reads.
#[derive(Debug, Clone)]
pub(crate) struct SourcedStep {
    pub step: CompiledStep,
    pub source: StepSource,
}

impl SourcedStep {
    /// What the step takes from a row; `None` where the column it reads holds no text.
    pub fn extract(&self, row: &ReadRow) -> Option<StepExtraction> {
        row.text_of(self.source).map(|text| self.step.extract(text))
    }

    /// What the step takes from a cell; the recipe is needed only to read an extracted column.
    pub fn extract_from_cell(&self, cell: &str, recipe: &CompiledRecipe) -> Option<StepExtraction> {
        match self.source {
            StepSource::Input => Some(self.step.extract(cell)),
            StepSource::Extracted(_) => self.extract(&recipe.read(cell)),
        }
    }

    /// What `apply` makes of the step in a row, also where the column it reads holds no text.
    pub fn outcome(&self, row: &ReadRow) -> StepExtraction {
        self.extract_from(row.text_of(self.source))
    }

    /// What the step takes from the text it reads; none if the step it reads from found none.
    fn extract_from(&self, text: Option<&str>) -> StepExtraction {
        match text {
            Some(text) => self.step.extract(text),
            None => self.step.extract_nothing(),
        }
    }
}

/// A cell, already read with the recipe's input settings, and what every step took from the
/// text it reads.
#[derive(Debug, Clone)]
pub(crate) struct ReadRow<'a> {
    recipe: &'a CompiledRecipe,
    cell: &'a str,
    extractions: Vec<StepExtraction>,
}

impl<'a> ReadRow<'a> {
    pub fn of(cell: &'a str, recipe: &'a CompiledRecipe) -> Self {
        let mut extracted: Vec<Option<StepExtraction>> = vec![None; recipe.steps().len()];
        for &place in recipe.reading_order() {
            let step = &recipe.steps()[place];
            let text = match step.source {
                StepSource::Input => Some(cell),
                StepSource::Extracted(source) => extracted[source]
                    .as_ref()
                    .and_then(StepExtraction::written_text),
            };
            extracted[place] = Some(step.extract_from(text));
        }
        Self {
            recipe,
            cell,
            extractions: extracted
                .into_iter()
                .map(|extraction| extraction.expect("the reading order lists every step"))
                .collect(),
        }
    }

    pub fn cell(&self) -> &'a str {
        self.cell
    }

    /// The text a step with this source reads; `None` where the step it reads from wrote none.
    pub fn text_of(&self, source: StepSource) -> Option<&str> {
        match source {
            StepSource::Input => Some(self.cell),
            StepSource::Extracted(place) => self.extractions[place].written_text(),
        }
    }

    /// The text every step reading this source takes from it, with the step's place.
    fn claims(&self, source: StepSource) -> impl Iterator<Item = (usize, Vec<Span>)> + '_ {
        self.recipe
            .steps()
            .iter()
            .zip(&self.extractions)
            .enumerate()
            .filter(move |(_, (step, _))| step.source == source)
            .map(|(place, (_, extraction))| (place, extraction.covered().collect()))
    }

    pub fn covered(&self, source: StepSource) -> Vec<Span> {
        self.claims(source).flat_map(|(_, spans)| spans).collect()
    }

    /// What the steps reading this source leave of it.
    pub fn residual(&self, source: StepSource) -> Residual {
        self.residual_after(source, &self.covered(source))
    }

    /// What is left of this source once the given text is taken.
    pub fn residual_after(&self, source: StepSource, taken: &[Span]) -> Residual {
        let text = self.text_of(source).unwrap_or_default();
        Residual::of(text, taken, self.recipe.tokenizer())
    }

    /// The text the steps that write a column take from this source, by the column's place.
    pub fn column_claims(&self, source: StepSource) -> Vec<(usize, Vec<Span>)> {
        self.claims(source)
            .filter_map(|(place, spans)| Some((self.recipe.column_place(place)?, spans)))
            .collect()
    }

    pub fn split(&self) -> SplitRow {
        let mut fields: Vec<Option<FieldOutcome>> = vec![None; self.extractions.len()];
        let mut shared_claims = SharedClaims::default();
        let mut residuals = Vec::with_capacity(self.recipe.sources().len());
        for &source in self.recipe.sources() {
            let covered = self.covered(source);
            let residual = self.residual_after(source, &covered);
            let signature = TextSignature::of(residual.text());
            let readers = self.recipe.steps().iter().zip(&self.extractions);
            for (place, (step, extraction)) in readers.enumerate() {
                if step.source == source {
                    fields[place] = step.step.settled_field(extraction, &covered, &signature);
                }
            }
            shared_claims.add_among(&self.column_claims(source));
            residuals.push(residual);
        }
        SplitRow {
            fields: fields.into_iter().flatten().collect(),
            residual: residuals.swap_remove(CompiledRecipe::INPUT_SOURCE),
            shared_claims,
        }
    }
}
