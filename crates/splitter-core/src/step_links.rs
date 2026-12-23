use crate::error::{Result, SplitterError};
use crate::identity::StepId;
use crate::recipe::Recipe;
use crate::step::{Step, StepKind};
use std::collections::BTreeSet;

/// Which steps read which columns: a step reads the recipe's input column or a column another
/// step extracts. That link, not the place in the list, decides which step works first.
impl Recipe {
    pub fn reads_input(&self, step: &Step) -> bool {
        step.source() == self.input.column
    }

    pub fn has_linked_steps(&self) -> bool {
        self.steps.values().any(|step| !self.reads_input(step))
    }

    pub fn has_extracted_columns(&self) -> bool {
        self.steps
            .values()
            .any(|step| step.extracted_column().is_some())
    }

    /// The columns a step may read: the input column, then those that hold extracted text.
    pub fn readable_columns(&self) -> Vec<&str> {
        let extracted = self
            .ordered_steps()
            .filter_map(|(_, step)| step.extracted_column());
        std::iter::once(self.input.column.as_str())
            .chain(extracted)
            .collect()
    }

    /// The step that extracts a column.
    pub fn extracting_step(&self, column: &str) -> Option<&StepId> {
        self.ordered_steps()
            .find(|(_, step)| step.extracted_column() == Some(column))
            .map(|(id, _)| id)
    }

    /// The steps that read a step's column, directly or through others, in the list's order.
    pub fn readers_of(&self, id: &StepId) -> Vec<&StepId> {
        let mut read: BTreeSet<&str> = self
            .steps
            .get(id)
            .and_then(Step::extracted_column)
            .into_iter()
            .collect();
        let mut readers: BTreeSet<&StepId> = BTreeSet::new();
        loop {
            let further: Vec<(&StepId, &Step)> = self
                .ordered_steps()
                .filter(|(reader, step)| read.contains(step.source()) && !readers.contains(reader))
                .collect();
            if further.is_empty() {
                break;
            }
            read.extend(
                further
                    .iter()
                    .filter_map(|(_, step)| step.extracted_column()),
            );
            readers.extend(further.into_iter().map(|(reader, _)| reader));
        }
        self.order
            .iter()
            .filter(|ordered| readers.contains(ordered))
            .collect()
    }

    /// The recipe as it would be without a step and those that read its column.
    pub fn without_step(&self, id: &StepId) -> Self {
        let mut without = self.clone();
        for removed in self.readers_of(id).into_iter().chain([id]) {
            without.steps.remove(removed);
            without.order.retain(|ordered| ordered != removed);
        }
        without
    }

    /// The steps in an order in which each comes after the step whose column it reads.
    pub(crate) fn steps_in_reading_order(&self) -> Result<Vec<&StepId>> {
        let mut waiting: Vec<(&StepId, &Step)> = self.ordered_steps().collect();
        let mut readable = BTreeSet::from([self.input.column.as_str()]);
        let mut in_order = Vec::with_capacity(waiting.len());
        while !waiting.is_empty() {
            let (ready, later): (Vec<_>, Vec<_>) = waiting
                .into_iter()
                .partition(|(_, step)| readable.contains(step.source()));
            if ready.is_empty() {
                return Err(self.unreadable_source(&later));
            }
            readable.extend(ready.iter().filter_map(|(_, step)| step.extracted_column()));
            in_order.extend(ready.into_iter().map(|(id, _)| id));
            waiting = later;
        }
        Ok(in_order)
    }

    /// Why none of these steps can read its column: one names a column that is not there, or
    /// they read each other in a circle.
    fn unreadable_source(&self, stuck: &[(&StepId, &Step)]) -> SplitterError {
        let readable = self.readable_columns();
        let unknown = stuck
            .iter()
            .find(|(_, step)| !readable.contains(&step.source()));
        SplitterError::InvalidRecipe(match unknown {
            Some((id, step)) => format!(
                "step {id} reads column '{}', which is neither the recipe's input column '{}' \
                 nor a column an extract_value step writes",
                step.source(),
                self.input.column
            ),
            None => {
                let circle: Vec<String> = stuck.iter().map(|(id, _)| id.to_string()).collect();
                format!(
                    "the steps {} read each other's columns in a circle",
                    circle.join(", ")
                )
            }
        })
    }

    /// Lets the steps that read a step's column follow it when the step is changed: they read
    /// it under its new name, and it has to stay a column of text.
    pub(crate) fn relink_readers(&mut self, former: &Step, changed: &Step) -> Result<()> {
        let Some(former_column) = former.extracted_column() else {
            return Ok(());
        };
        let readers = self
            .steps
            .values_mut()
            .filter(|step| step.source() == former_column);
        for reader in readers {
            let column = changed.extracted_column().ok_or_else(|| {
                SplitterError::decision(format!(
                    "other rules read the column '{former_column}', so its rule has to stay of type {}",
                    StepKind::ExtractValue.label()
                ))
            })?;
            reader.read_from(column);
        }
        Ok(())
    }
}
