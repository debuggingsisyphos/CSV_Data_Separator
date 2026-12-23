use crate::csv_source::{CsvSource, ExampleRows, RaggedRows, TextEncoding};
use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use crate::normalize::FileFingerprint;
use crate::preparation::{ChangeIndex, PreparationRule};
use crate::proposal::{RowTally, ValueCount};
use crate::reading::RowNumber;
use crate::recipe::{ENGINE_VERSION, Placement, Recipe};
use crate::replacing_file::ReplacingFile;
use crate::split::{CompiledRecipe, FieldStatus, SplitRow};
use crate::step::Step;
use crate::warning::Warning;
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
/// The layout of the report files; 2 lists warnings as objects with a `kind`, 3 adds how the
/// file was read and prepared.
pub const REPORT_VERSION: u32 = 3;

#[derive(Debug, Clone, Copy)]
pub struct ApplyOptions {
    pub status_column: bool,
    pub byte_order_mark: bool,
    pub drift_tolerance: f64,
}

/// One recipe of a plan with the columns it reads.
struct PlannedRecipe<'a> {
    recipe: &'a Recipe,
    compiled: &'a CompiledRecipe,
    source_index: usize,
    key_index: Option<usize>,
}

impl PlannedRecipe<'_> {
    fn row_label(&self, record: &[String], row_index: usize) -> String {
        match self.key_index {
            Some(index) => record[index].clone(),
            None => format!("row {}", row_index + FIRST_DATA_ROW),
        }
    }
}

/// Splits a file with one recipe per column and writes one output file.
pub struct ApplyJob<'a> {
    plan: Vec<PlannedRecipe<'a>>,
    source: &'a CsvSource,
}

impl<'a> ApplyJob<'a> {
    pub fn new(
        recipe: &'a Recipe,
        compiled: &'a CompiledRecipe,
        source: &'a CsvSource,
    ) -> Result<Self> {
        Self::for_plan(vec![(recipe, compiled)], source)
    }

    pub fn for_plan(
        recipes: Vec<(&'a Recipe, &'a CompiledRecipe)>,
        source: &'a CsvSource,
    ) -> Result<Self> {
        let mut split_columns = BTreeSet::new();
        let mut plan = Vec::new();
        for (recipe, compiled) in recipes {
            recipe.validate_against(source.headers())?;
            let column = &recipe.input.column;
            if !split_columns.insert(column.clone()) {
                return Err(SplitterError::InvalidRecipe(format!(
                    "two recipes split the column '{column}'"
                )));
            }
            let key_index = match &recipe.input.key_column {
                Some(key) => Some(source.column_index(key)?),
                None => None,
            };
            plan.push(PlannedRecipe {
                recipe,
                compiled,
                source_index: source.column_index(column)?,
                key_index,
            });
        }
        Ok(Self { plan, source })
    }

    pub fn run(&self, mut output: impl Write, options: &ApplyOptions) -> Result<PlanReport> {
        let started = Instant::now();
        let layout = OutputLayout::new(&self.plan, self.source.headers(), options)?;
        if options.byte_order_mark {
            output
                .write_all(TextEncoding::byte_order_mark())
                .map_err(|error| SplitterError::io(Path::new("output"), error))?;
        }
        let mut writer = csv::WriterBuilder::new()
            .delimiter(self.source.dialect().delimiter)
            .from_writer(output);
        writer.write_record(layout.header())?;
        let mut statistics: Vec<ApplyStatistics> = self
            .plan
            .iter()
            .map(|planned| ApplyStatistics::new(planned.recipe, planned.compiled))
            .collect();
        let mut rows = 0;
        for (row_index, record) in self.source.source_records().enumerate() {
            let record = record?;
            rows += 1;
            let mut derived = Vec::with_capacity(self.plan.len());
            for (planned, statistics) in self.plan.iter().zip(&mut statistics) {
                let split = planned.compiled.split(&record.fields[planned.source_index]);
                let row_label = planned.row_label(&record.fields, row_index);
                statistics.record(&row_label, &split, planned.compiled);
                statistics.ragged.note(&record, planned.key_index);
                derived.push(layout.derived(&split, &planned.compiled.output_columns()));
            }
            writer.write_record(layout.compose(record.fields, derived))?;
        }
        writer
            .flush()
            .map_err(|error| SplitterError::io(Path::new("output"), error))?;
        let reading = ReadingReport::of(self.source)?;
        let reports = self
            .plan
            .iter()
            .zip(statistics)
            .map(|(planned, statistics)| {
                statistics.into_report(planned, self.source, &reading, options, started)
            })
            .collect();
        Ok(PlanReport {
            report_version: REPORT_VERSION,
            engine_version: ENGINE_VERSION.to_string(),
            input_file: self.source.file_name().to_string(),
            input_sha256: self.source.fingerprint().clone(),
            rows,
            reading,
            duration_ms: started.elapsed().as_millis(),
            recipes: reports,
        })
    }
}

/// Where each recipe's new columns go between the input columns.
struct OutputLayout {
    input_headers: Vec<String>,
    insert_at: Vec<usize>,
    new_headers: Vec<Vec<String>>,
    status_column: bool,
}

impl OutputLayout {
    fn new(
        plan: &[PlannedRecipe],
        input_headers: &[String],
        options: &ApplyOptions,
    ) -> Result<Self> {
        let mut insert_at = Vec::new();
        let mut new_headers = Vec::new();
        let mut taken: BTreeSet<&str> = input_headers.iter().map(String::as_str).collect();
        for planned in plan {
            let recipe = planned.recipe;
            let mut headers: Vec<String> = recipe
                .output_columns()
                .iter()
                .map(|name| name.to_string())
                .collect();
            headers.push(recipe.output.residual_column.clone());
            if options.status_column {
                headers.push(format!("{}{STATUS_COLUMN_SUFFIX}", recipe.input.column));
            }
            insert_at.push(match recipe.output.placement {
                Placement::AfterSource => planned.source_index + 1,
                Placement::End => input_headers.len(),
            });
            new_headers.push(headers);
        }
        for header in new_headers.iter().flatten() {
            if !taken.insert(header) {
                return Err(SplitterError::InvalidRecipe(format!(
                    "the output column '{header}' would be written twice"
                )));
            }
        }
        Ok(Self {
            input_headers: input_headers.to_vec(),
            insert_at,
            new_headers,
            status_column: options.status_column,
        })
    }

    fn header(&self) -> Vec<String> {
        self.compose(self.input_headers.clone(), self.new_headers.clone())
    }

    fn derived(&self, split: &SplitRow, columns: &[&str]) -> Vec<String> {
        let mut derived: Vec<String> = split
            .fields
            .iter()
            .map(|field| field.value.clone())
            .collect();
        derived.push(split.residual.text().to_string());
        if self.status_column {
            derived.push(Self::status_text(split, columns));
        }
        derived
    }

    /// The input cells with each recipe's derived cells inserted at its place.
    fn compose(&self, base: Vec<String>, mut derived: Vec<Vec<String>>) -> Vec<String> {
        let width = base.len() + derived.iter().map(Vec::len).sum::<usize>();
        let mut row = Vec::with_capacity(width);
        let mut base = base.into_iter();
        for position in 0..=self.input_headers.len() {
            for (cells, insert_at) in derived.iter_mut().zip(&self.insert_at) {
                if *insert_at == position {
                    row.append(cells);
                }
            }
            row.extend(base.next());
        }
        row
    }

    fn status_text(split: &SplitRow, columns: &[&str]) -> String {
        columns
            .iter()
            .zip(&split.fields)
            .filter(|(_, field)| field.status.is_worth_a_look())
            .map(|(column, field)| format!("{column}:{}", field.status.label()))
            .collect::<Vec<_>>()
            .join(STATUS_SEPARATOR)
    }
}

/// The reports of all recipes that split one file; a single recipe is saved in its own format.
#[derive(Debug, Clone, Serialize)]
pub struct PlanReport {
    pub report_version: u32,
    pub engine_version: String,
    pub input_file: String,
    pub input_sha256: ContentHash,
    pub rows: usize,
    pub reading: ReadingReport,
    pub duration_ms: u128,
    pub recipes: Vec<ApplyReport>,
}

impl PlanReport {
    const INPUT_FINGERPRINT_KEY: &'static str = "input_sha256";

    /// The fingerprint of the input a saved report was written for, if it can be read.
    pub fn input_of(path: &Path) -> Option<String> {
        let text = std::fs::read_to_string(path).ok()?;
        let report: serde_json::Value = serde_json::from_str(&text).ok()?;
        let fingerprint = report.get(Self::INPUT_FINGERPRINT_KEY)?.as_str()?;
        Some(fingerprint.to_string())
    }

    pub fn has_warnings(&self) -> bool {
        self.recipes.iter().any(ApplyReport::has_warnings)
    }

    pub fn into_single(self) -> Option<ApplyReport> {
        match <[ApplyReport; 1]>::try_from(self.recipes) {
            Ok([only]) => Some(only),
            Err(_) => None,
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let [only] = self.recipes.as_slice() {
            return only.save(path);
        }
        let json = serde_json::to_string_pretty(self).expect("reports always serialize to JSON");
        ReplacingFile::write_all_to(path, json.as_bytes())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyReport {
    pub report_version: u32,
    pub recipe: String,
    pub engine_version: String,
    pub input_file: String,
    pub input_sha256: ContentHash,
    pub rows: usize,
    pub reading: ReadingReport,
    pub duration_ms: u128,
    pub steps: Vec<StepReport>,
    pub residual: ResidualReport,
    pub map_files: Vec<FileFingerprint>,
    pub ragged_rows: RaggedRows,
    #[serde(serialize_with = "crate::warning::serialize_listed")]
    pub warnings: Vec<Warning>,
}

/// How the file was read and what each preparation rule changed.
#[derive(Debug, Clone, Serialize)]
pub struct ReadingReport {
    pub encoding: TextEncoding,
    pub delimiter: String,
    pub quotes_mark_fields: bool,
    pub header_row: RowNumber,
    pub rows_above_header: usize,
    pub empty_rows_left_out: usize,
    pub rows_with_extra_fields_left_out: ExampleRows,
    pub columns_left_out: usize,
    pub rules: Vec<RuleReport>,
}

impl ReadingReport {
    pub fn of(source: &CsvSource) -> Result<Self> {
        let reading = source.reading();
        let changes = if reading.prepare.is_empty() {
            ChangeIndex::default()
        } else {
            source.changes()?
        };
        let rules = reading
            .prepare
            .iter()
            .enumerate()
            .map(|(index, rule)| RuleReport {
                rule: rule.clone(),
                cells_changed: changes.counts_by_column(index),
            })
            .collect();
        Ok(Self {
            encoding: source.dialect().encoding,
            delimiter: source.dialect().delimiter_label(),
            quotes_mark_fields: reading.quotes_mark_fields,
            header_row: reading.header_row,
            rows_above_header: source.rows_above_header(),
            empty_rows_left_out: source.empty_rows_left_out(),
            rows_with_extra_fields_left_out: source.rows_with_extra_fields_left_out().clone(),
            columns_left_out: source.left_out_columns(),
            rules,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleReport {
    #[serde(flatten)]
    pub rule: PreparationRule,
    pub cells_changed: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StepReport {
    pub column: String,
    /// The extracted column the step reads; its figures count only the rows that is filled in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reads: Option<String>,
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
    pub top_tokens: Vec<ValueCount>,
}

impl ApplyReport {
    pub fn has_warnings(&self) -> bool {
        !self.warnings.is_empty()
    }

    /// Whether a warning asks a person to look at how the recipe splits.
    pub fn needs_review(&self) -> bool {
        self.warnings.iter().any(Warning::needs_review)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self).expect("reports always serialize to JSON");
        ReplacingFile::write_all_to(path, json.as_bytes())
    }
}

impl StepReport {
    /// The rows in which the step had text to read.
    pub fn rows_read(&self) -> usize {
        let all: usize = self.statuses.values().map(|tally| tally.rows).sum();
        all - self.rows_with(FieldStatus::SourceEmpty)
    }

    pub fn rows_with(&self, status: FieldStatus) -> usize {
        self.statuses.get(&status).map_or(0, |tally| tally.rows)
    }
}

struct ApplyStatistics {
    rows: usize,
    columns: Vec<String>,
    reads: Vec<Option<String>>,
    creation_coverage: Vec<Option<f64>>,
    statuses: Vec<BTreeMap<FieldStatus, StatusTally>>,
    residual_rows: usize,
    residual_tokens: RowTally,
    seen_keys: BTreeSet<String>,
    duplicate_keys: usize,
    ragged: RaggedRows,
    shared_claims: BTreeMap<(usize, usize), ExampleRows>,
}

impl ApplyStatistics {
    fn new(recipe: &Recipe, compiled: &CompiledRecipe) -> Self {
        let columns: Vec<String> = compiled
            .output_columns()
            .iter()
            .map(|name| name.to_string())
            .collect();
        let column_steps: Vec<&Step> = recipe
            .ordered_steps()
            .map(|(_, step)| step)
            .filter(|step| step.output_column().is_some())
            .collect();
        let creation_coverage = column_steps
            .iter()
            .map(|step| step.provenance().stats.as_ref().map(|stats| stats.coverage))
            .collect();
        let reads = column_steps
            .iter()
            .map(|step| (!recipe.reads_input(step)).then(|| step.source().to_string()))
            .collect();
        Self {
            rows: 0,
            statuses: vec![BTreeMap::new(); columns.len()],
            columns,
            reads,
            creation_coverage,
            residual_rows: 0,
            residual_tokens: RowTally::default(),
            seen_keys: BTreeSet::new(),
            duplicate_keys: 0,
            ragged: RaggedRows::default(),
            shared_claims: BTreeMap::new(),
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
            if field.status.is_worth_a_look() && tally.examples.len() < EXAMPLES_PER_STATUS {
                tally.examples.push(row_label.to_string());
            }
        }
        for &pair in &split.shared_claims.0 {
            let rows = self.shared_claims.entry(pair).or_default();
            rows.add(|| row_label.to_string());
        }
        if !split.residual.is_empty() {
            self.residual_rows += 1;
            split
                .residual
                .count_tokens(&mut self.residual_tokens, compiled.tokenizer());
        }
    }

    fn into_report(
        self,
        planned: &PlannedRecipe,
        source: &CsvSource,
        reading: &ReadingReport,
        options: &ApplyOptions,
        started: Instant,
    ) -> ApplyReport {
        let recipe = planned.recipe;
        let mut warnings = Vec::new();
        let steps: Vec<StepReport> = self
            .columns
            .iter()
            .zip(self.reads)
            .zip(self.statuses)
            .zip(&self.creation_coverage)
            .map(|(((column, reads), statuses), creation)| {
                let matched: usize = statuses
                    .iter()
                    .filter(|(status, _)| status.has_value())
                    .map(|(_, tally)| tally.rows)
                    .sum();
                let without_source = statuses
                    .get(&FieldStatus::SourceEmpty)
                    .map_or(0, |tally| tally.rows);
                let read_rows = self.rows - without_source;
                let coverage = crate::share(matched, read_rows);
                let has_rows_to_compare = read_rows > 0 || without_source == 0;
                let drift = creation
                    .filter(|_| has_rows_to_compare)
                    .map(|creation| coverage - creation);
                if drift.is_some_and(|drift| drift < -options.drift_tolerance) {
                    warnings.push(Warning::Drift {
                        column: column.clone(),
                        coverage_at_creation: creation.unwrap_or_default(),
                        coverage,
                    });
                }
                for (status, tally) in statuses
                    .iter()
                    .filter(|(status, _)| status.needs_attention())
                {
                    warnings.push(Warning::StatusNeedsAttention {
                        column: column.clone(),
                        status: *status,
                        rows: tally.rows,
                    });
                }
                StepReport {
                    column: column.clone(),
                    reads,
                    coverage,
                    coverage_at_creation: *creation,
                    drift,
                    statuses,
                }
            })
            .collect();
        if self.duplicate_keys > 0 && recipe.input.key_column.is_some() {
            warnings.push(Warning::DuplicateKeys {
                rows: self.duplicate_keys,
            });
        }
        for ((first, second), rows) in &self.shared_claims {
            warnings.push(Warning::OverlappingClaims {
                first_column: self.columns[*first].clone(),
                second_column: self.columns[*second].clone(),
                rows: rows.rows,
                examples: rows.examples.clone(),
            });
        }
        if self.ragged.has_extra_fields() {
            warnings.push(Warning::ExtraFields {
                rows: self.ragged.extra_fields.rows,
                examples: self.ragged.extra_fields.examples.clone(),
            });
        }
        let (file, expected) = (source.dialect(), recipe.input.dialect());
        if file != expected {
            warnings.push(Warning::DialectMismatch {
                recipe_delimiter: char::from(expected.delimiter),
                recipe_encoding: expected.encoding,
                file_delimiter: char::from(file.delimiter),
                file_encoding: file.encoding,
            });
        }
        let missing = recipe.input.missing_preparation(source.reading());
        if !missing.is_empty() {
            warnings.push(Warning::MissingPreparation {
                column: recipe.input.column.clone(),
                rules: missing,
            });
        }
        ApplyReport {
            report_version: REPORT_VERSION,
            recipe: recipe.name.clone(),
            engine_version: ENGINE_VERSION.to_string(),
            input_file: source.file_name().to_string(),
            input_sha256: source.fingerprint().clone(),
            rows: self.rows,
            reading: reading.clone(),
            duration_ms: started.elapsed().as_millis(),
            steps,
            residual: ResidualReport {
                non_empty_rows: self.residual_rows,
                top_tokens: self.residual_tokens.top(TOP_RESIDUAL_TOKENS),
            },
            map_files: planned.compiled.map_files().to_vec(),
            ragged_rows: self.ragged,
            warnings,
        }
    }
}
