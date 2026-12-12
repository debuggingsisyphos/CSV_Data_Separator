use crate::csv_source::{CsvSource, TextEncoding};
use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use crate::normalize::FileFingerprint;
use crate::recipe::{ENGINE_VERSION, Placement, Recipe};
use crate::split::{CompiledRecipe, FieldStatus, SplitRow};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::time::Instant;

const STATUS_SEPARATOR: &str = "; ";
const STATUS_COLUMN_SUFFIX: &str = "_Status";
const EXAMPLES_PER_STATUS: usize = 5;
const TOP_RESIDUAL_TOKENS: usize = 10;
const FIRST_DATA_ROW: usize = 1;

#[derive(Debug, Clone, Copy)]
pub struct ApplyOptions {
    pub status_column: bool,
    pub byte_order_mark: bool,
    pub drift_tolerance: f64,
}

pub struct ApplyJob<'a> {
    recipe: &'a Recipe,
    compiled: &'a CompiledRecipe,
    source: &'a CsvSource,
}

impl<'a> ApplyJob<'a> {
    pub fn new(
        recipe: &'a Recipe,
        compiled: &'a CompiledRecipe,
        source: &'a CsvSource,
    ) -> Result<Self> {
        recipe.validate_against(source.headers())?;
        Ok(Self {
            recipe,
            compiled,
            source,
        })
    }

    pub fn run(&self, mut output: impl Write, options: &ApplyOptions) -> Result<ApplyReport> {
        let started = Instant::now();
        let source_index = self.source.column_index(&self.recipe.input.column)?;
        let key_index = match &self.recipe.input.key_column {
            Some(key) => Some(self.source.column_index(key)?),
            None => None,
        };
        let layout = OutputLayout::new(self.recipe, self.source.headers(), source_index, options);
        if options.byte_order_mark {
            output
                .write_all(TextEncoding::byte_order_mark())
                .map_err(|error| SplitterError::io(Path::new("output"), error))?;
        }
        let mut writer = csv::WriterBuilder::new()
            .delimiter(self.source.dialect().delimiter)
            .from_writer(output);
        writer.write_record(layout.header())?;
        let mut statistics = ApplyStatistics::new(self.recipe, self.compiled);
        for (row_index, record) in self.source.records().enumerate() {
            let record = record?;
            let split = self.compiled.split(&record[source_index]);
            let row_label = match key_index {
                Some(index) => record[index].clone(),
                None => format!("row {}", row_index + FIRST_DATA_ROW),
            };
            statistics.record(&row_label, &split, self.compiled);
            writer.write_record(layout.row(record, &split, &self.compiled.output_columns()))?;
        }
        writer
            .flush()
            .map_err(|error| SplitterError::io(Path::new("output"), error))?;
        Ok(statistics.into_report(self, options, started))
    }
}

struct OutputLayout {
    input_headers: Vec<String>,
    insert_at: usize,
    new_headers: Vec<String>,
    status_column: bool,
}

impl OutputLayout {
    fn new(
        recipe: &Recipe,
        input_headers: &[String],
        source_index: usize,
        options: &ApplyOptions,
    ) -> Self {
        let mut new_headers: Vec<String> = recipe
            .output_columns()
            .iter()
            .map(|name| name.to_string())
            .collect();
        new_headers.push(recipe.output.residual_column.clone());
        if options.status_column {
            new_headers.push(format!("{}{STATUS_COLUMN_SUFFIX}", recipe.input.column));
        }
        let insert_at = match recipe.output.placement {
            Placement::AfterSource => source_index + 1,
            Placement::End => input_headers.len(),
        };
        Self {
            input_headers: input_headers.to_vec(),
            insert_at,
            new_headers,
            status_column: options.status_column,
        }
    }

    fn header(&self) -> Vec<String> {
        self.splice(self.input_headers.clone(), self.new_headers.clone())
    }

    fn row(&self, record: Vec<String>, split: &SplitRow, columns: &[&str]) -> Vec<String> {
        let mut derived: Vec<String> = split
            .fields
            .iter()
            .map(|field| field.value.clone())
            .collect();
        derived.push(split.residual.text().to_string());
        if self.status_column {
            derived.push(Self::status_text(split, columns));
        }
        self.splice(record, derived)
    }

    fn splice(&self, mut base: Vec<String>, derived: Vec<String>) -> Vec<String> {
        base.splice(self.insert_at..self.insert_at, derived);
        base
    }

    fn status_text(split: &SplitRow, columns: &[&str]) -> String {
        columns
            .iter()
            .zip(&split.fields)
            .filter(|(_, field)| field.status.needs_attention())
            .map(|(column, field)| format!("{column}:{}", field.status.label()))
            .collect::<Vec<_>>()
            .join(STATUS_SEPARATOR)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyReport {
    pub recipe: String,
    pub engine_version: String,
    pub input_file: String,
    pub input_sha256: ContentHash,
    pub rows: usize,
    pub duration_ms: u128,
    pub steps: Vec<StepReport>,
    pub residual: ResidualReport,
    pub map_files: Vec<FileFingerprint>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StepReport {
    pub column: String,
    pub coverage: f64,
    pub coverage_at_creation: Option<f64>,
    pub drift: Option<f64>,
    pub statuses: BTreeMap<FieldStatus, StatusTally>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StatusTally {
    pub rows: usize,
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResidualReport {
    pub non_empty_rows: usize,
    pub top_tokens: Vec<TokenCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TokenCount {
    pub token: String,
    pub rows: usize,
}

impl ApplyReport {
    pub fn has_warnings(&self) -> bool {
        !self.warnings.is_empty()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self).expect("reports always serialize to JSON");
        std::fs::write(path, json).map_err(|error| SplitterError::io(path, error))
    }
}

impl StepReport {
    pub fn rows_with(&self, status: FieldStatus) -> usize {
        self.statuses.get(&status).map_or(0, |tally| tally.rows)
    }
}

struct ApplyStatistics {
    rows: usize,
    columns: Vec<String>,
    creation_coverage: Vec<Option<f64>>,
    statuses: Vec<BTreeMap<FieldStatus, StatusTally>>,
    residual_rows: usize,
    residual_tokens: BTreeMap<String, usize>,
    seen_keys: BTreeSet<String>,
    duplicate_keys: usize,
}

impl ApplyStatistics {
    fn new(recipe: &Recipe, compiled: &CompiledRecipe) -> Self {
        let columns: Vec<String> = compiled
            .output_columns()
            .iter()
            .map(|name| name.to_string())
            .collect();
        let creation_coverage = recipe
            .ordered_steps()
            .filter(|(_, step)| step.output_column().is_some())
            .map(|(_, step)| step.provenance().stats.as_ref().map(|stats| stats.coverage))
            .collect();
        Self {
            rows: 0,
            statuses: vec![BTreeMap::new(); columns.len()],
            columns,
            creation_coverage,
            residual_rows: 0,
            residual_tokens: BTreeMap::new(),
            seen_keys: BTreeSet::new(),
            duplicate_keys: 0,
        }
    }

    fn record(&mut self, row_label: &str, split: &SplitRow, compiled: &CompiledRecipe) {
        self.rows += 1;
        if !self.seen_keys.insert(row_label.to_string()) {
            self.duplicate_keys += 1;
        }
        for (tallies, field) in self.statuses.iter_mut().zip(&split.fields) {
            let tally = tallies.entry(field.status).or_default();
            tally.rows += 1;
            if field.status.needs_attention() && tally.examples.len() < EXAMPLES_PER_STATUS {
                tally.examples.push(row_label.to_string());
            }
        }
        if !split.residual.is_empty() {
            self.residual_rows += 1;
            let tokens: BTreeSet<String> = compiled
                .tokenizer()
                .tokenize(split.residual.text())
                .into_iter()
                .map(|token| token.text)
                .collect();
            for token in tokens {
                *self.residual_tokens.entry(token).or_default() += 1;
            }
        }
    }

    fn into_report(self, job: &ApplyJob, options: &ApplyOptions, started: Instant) -> ApplyReport {
        let mut warnings = Vec::new();
        let steps: Vec<StepReport> = self
            .columns
            .iter()
            .zip(self.statuses)
            .zip(&self.creation_coverage)
            .map(|((column, statuses), creation)| {
                let matched: usize = statuses
                    .iter()
                    .filter(|(status, _)| status.has_value())
                    .map(|(_, tally)| tally.rows)
                    .sum();
                let coverage = share(matched, self.rows);
                let drift = creation.map(|creation| coverage - creation);
                if drift.is_some_and(|drift| drift < -options.drift_tolerance) {
                    warnings.push(format!(
                        "{column}: coverage dropped from {:.3} to {coverage:.3}",
                        creation.unwrap_or_default()
                    ));
                }
                for (status, tally) in statuses
                    .iter()
                    .filter(|(status, _)| status.needs_attention())
                {
                    warnings.push(format!("{column}: {} rows {}", tally.rows, status.label()));
                }
                StepReport {
                    column: column.clone(),
                    coverage,
                    coverage_at_creation: *creation,
                    drift,
                    statuses,
                }
            })
            .collect();
        if self.duplicate_keys > 0 && job.recipe.input.key_column.is_some() {
            warnings.push(format!(
                "the key column has {} duplicate values",
                self.duplicate_keys
            ));
        }
        if job.source.dialect() != job.recipe.input.dialect() {
            warnings.push("the input's delimiter or encoding differs from the recipe".to_string());
        }
        let mut top_tokens: Vec<TokenCount> = self
            .residual_tokens
            .into_iter()
            .map(|(token, rows)| TokenCount { token, rows })
            .collect();
        top_tokens.sort_by(|first, second| {
            second
                .rows
                .cmp(&first.rows)
                .then_with(|| first.token.cmp(&second.token))
        });
        top_tokens.truncate(TOP_RESIDUAL_TOKENS);
        ApplyReport {
            recipe: job.recipe.name.clone(),
            engine_version: ENGINE_VERSION.to_string(),
            input_file: job.source.file_name().to_string(),
            input_sha256: job.source.fingerprint().clone(),
            rows: self.rows,
            duration_ms: started.elapsed().as_millis(),
            steps,
            residual: ResidualReport {
                non_empty_rows: self.residual_rows,
                top_tokens,
            },
            map_files: job.compiled.map_files().to_vec(),
            warnings,
        }
    }
}

pub fn share(part: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        part as f64 / total as f64
    }
}
