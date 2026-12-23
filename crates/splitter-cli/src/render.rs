use crate::messages;
use console::style;
use splitter_core::{
    AnalyzedSample, ApplyReport, ChangeIndex, CharacterInventory, ColumnSample, CsvFolder,
    EvaluationReport, ExampleRows, FieldStatus, FileCheck, FileState, HiddenCharacter, PlanReport,
    PreparationRule, ReadingFinding, ReadingReport, SourceProfile, ValueCount,
};
use splitter_core::{CsvSource, DelimiterOrigin};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

const PERCENT: f64 = 100.0;
const LABEL_WIDTH: usize = 14;
const NUMBER_WIDTH: usize = 8;
pub const VALUE_SEPARATOR: &str = " · ";
pub const TOP_TOKENS_SHOWN: usize = 12;

pub trait LabeledWrite {
    fn write_labeled(&mut self, label: &str, value: impl fmt::Display) -> fmt::Result;
    fn writeln_labeled(&mut self, label: &str, value: impl fmt::Display) -> fmt::Result;
}

impl LabeledWrite for fmt::Formatter<'_> {
    fn write_labeled(&mut self, label: &str, value: impl fmt::Display) -> fmt::Result {
        write!(self, "{label:<LABEL_WIDTH$}{value}")
    }

    fn writeln_labeled(&mut self, label: &str, value: impl fmt::Display) -> fmt::Result {
        writeln!(self, "{label:<LABEL_WIDTH$}{value}")
    }
}

pub fn counts(values: &[ValueCount], limit: usize) -> String {
    values
        .iter()
        .take(limit)
        .map(|count| format!("{} ({})", count.value, count.rows))
        .collect::<Vec<_>>()
        .join(VALUE_SEPARATOR)
}

pub fn percent(share: f64) -> String {
    format!("{:.1} %", share * PERCENT)
}

fn widest<'a>(names: impl Iterator<Item = &'a str>) -> usize {
    names
        .map(|name| name.chars().count())
        .max()
        .unwrap_or_default()
}

fn example_rows(rows: &ExampleRows) -> String {
    format!("{} ({})", rows.rows, rows.examples.join(", "))
}

/// The rows whose field count differs from the header's; extra fields are highlighted, as they
/// are not written to the output.
pub struct InspectView<'a> {
    pub source: &'a CsvSource,
    pub profile: &'a SourceProfile,
    pub changes: &'a ChangeIndex,
    pub findings: &'a [ReadingFinding],
    pub characters: &'a CharacterInventory,
    pub column: Option<ColumnDetails<'a>>,
}

pub struct ColumnDetails<'a> {
    pub sample: &'a ColumnSample,
    pub analyzed: &'a AnalyzedSample,
}

impl fmt::Display for InspectView<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dialect = self.source.dialect();
        formatter.writeln_labeled(messages::LABEL_FILE, self.source.file_name())?;
        formatter.writeln_labeled(messages::LABEL_ENCODING, dialect.encoding.label())?;
        let delimiter = match self.source.delimiter_origin() {
            DelimiterOrigin::Assumed => {
                format!(
                    "{} ({})",
                    dialect.delimiter_label(),
                    messages::DELIMITER_ASSUMED
                )
            }
            DelimiterOrigin::Detected | DelimiterOrigin::Chosen => dialect.delimiter_label(),
        };
        formatter.writeln_labeled(messages::LABEL_DELIMITER, delimiter)?;
        formatter.writeln_labeled(messages::LABEL_ROWS, self.profile.rows)?;
        let left_out = [
            (
                self.source.rows_above_header(),
                messages::ROW_ABOVE_HEADER,
                messages::ROWS_ABOVE_HEADER,
            ),
            (
                self.source.empty_rows_left_out(),
                messages::EMPTY_ROW,
                messages::EMPTY_ROWS,
            ),
            (
                self.source.left_out_columns(),
                messages::EMPTY_UNNAMED_COLUMN,
                messages::EMPTY_UNNAMED_COLUMNS,
            ),
        ];
        for (count, one, many) in left_out {
            if count > 0 {
                let noun = if count == 1 { one } else { many };
                formatter.writeln_labeled(messages::LABEL_LEFT_OUT, format!("{count} {noun}"))?;
            }
        }
        let with_extra_fields = self.source.rows_with_extra_fields_left_out();
        if with_extra_fields.rows > 0 {
            formatter.writeln_labeled(
                messages::LABEL_EXTRA_FIELDS_LEFT_OUT,
                example_rows(with_extra_fields),
            )?;
        }
        let short_rows = &self.profile.ragged.missing_fields;
        if short_rows.rows > 0 {
            formatter.writeln_labeled(messages::LABEL_SHORT_ROWS, example_rows(short_rows))?;
        }
        let rules = &self.source.reading().prepare;
        write!(
            formatter,
            "{}",
            PreparationLines::of_source(rules, self.changes)
        )?;
        write!(formatter, "{}", FindingLines(self.findings))?;
        write!(formatter, "{}", CharacterLines(self.characters))?;
        writeln!(formatter, "{}", style(messages::LABEL_COLUMNS).bold())?;
        let name_width = widest(
            self.profile
                .columns
                .iter()
                .map(|column| column.name.as_str()),
        );
        for column in &self.profile.columns {
            writeln!(
                formatter,
                "  {:<name_width$}  {:>NUMBER_WIDTH$}  {}",
                column.name,
                column.filled_rows,
                percent(self.profile.filled_share(column)),
            )?;
        }
        if let Some(column) = &self.column {
            write!(formatter, "{column}")?;
        }
        Ok(())
    }
}

/// Each preparation rule with the cells it changed per column.
struct PreparationLines<'a>(Vec<(&'a PreparationRule, BTreeMap<String, usize>)>);

impl<'a> PreparationLines<'a> {
    fn of_source(rules: &'a [PreparationRule], changes: &ChangeIndex) -> Self {
        let counts = (0..rules.len()).map(|rule| changes.counts_by_column(rule));
        Self(rules.iter().zip(counts).collect())
    }

    fn of_report(reading: &'a ReadingReport) -> Self {
        Self(
            reading
                .rules
                .iter()
                .map(|rule| (&rule.rule, rule.cells_changed.clone()))
                .collect(),
        )
    }
}

impl fmt::Display for PreparationLines<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return Ok(());
        }
        writeln!(formatter, "{}", style(messages::LABEL_PREPARATION).bold())?;
        for (index, (rule, counts)) in self.0.iter().enumerate() {
            let counts = if counts.is_empty() {
                messages::NO_CELLS_CHANGED.to_string()
            } else {
                let by_column: Vec<String> = counts
                    .iter()
                    .map(|(column, count)| format!("{column} {count}"))
                    .collect();
                by_column.join(VALUE_SEPARATOR)
            };
            writeln!(formatter, "  {}  {rule}: {counts}", index + 1)?;
        }
        Ok(())
    }
}

struct FindingLines<'a>(&'a [ReadingFinding]);

impl fmt::Display for FindingLines<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return Ok(());
        }
        writeln!(formatter, "{}", style(messages::LABEL_FINDINGS).bold())?;
        for finding in self.0 {
            writeln!(formatter, "  {}", style(finding).yellow())?;
            if !finding.rows.examples.is_empty() {
                let examples = finding.rows.examples.join(VALUE_SEPARATOR);
                writeln!(formatter, "    {} {examples}", messages::LABEL_FOR_EXAMPLE)?;
            }
            if let Some(remedy) = &finding.remedy {
                writeln!(formatter, "    = {}: {remedy}", messages::HELP)?;
            }
            if let Some(advice) = finding.advice() {
                writeln!(formatter, "    = {}: {advice}", messages::NOTE)?;
            }
        }
        Ok(())
    }
}

struct CharacterLines<'a>(&'a CharacterInventory);

impl CharacterLines<'_> {
    const REPLACEMENT_FOR_UNSEEN: char = '·';

    /// The character as it is printed: one that cannot be seen is shown as a dot.
    fn shown(character: char) -> char {
        let unseen = character.is_whitespace()
            || character.is_control()
            || HiddenCharacter::ALL
                .iter()
                .any(|hidden| hidden.includes(character));
        if unseen {
            Self::REPLACEMENT_FOR_UNSEEN
        } else {
            character
        }
    }
}

impl fmt::Display for CharacterLines<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let listed = self.0.by_frequency();
        if listed.is_empty() && self.0.letters.is_empty() {
            return Ok(());
        }
        writeln!(formatter, "{}", style(messages::LABEL_CHARACTERS).bold())?;
        for (character, count) in listed {
            let columns: Vec<&str> = count.by_column.keys().map(String::as_str).collect();
            writeln!(
                formatter,
                "  {}  {:<8}{:>NUMBER_WIDTH$}  {}",
                Self::shown(character),
                CharacterInventory::code_point(character),
                count.total,
                columns.join(", "),
            )?;
        }
        if !self.0.letters.is_empty() {
            let letters: String = self.0.letters.keys().collect();
            let total: usize = self.0.letters.values().map(|count| count.total).sum();
            writeln!(
                formatter,
                "  {}  {letters} ({total})",
                messages::LABEL_LETTERS
            )?;
        }
        Ok(())
    }
}

impl fmt::Display for ColumnDetails<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            formatter,
            "{} '{}'",
            style(messages::LABEL_SAMPLE_VALUES).bold(),
            self.sample.column()
        )?;
        for cell in self.sample.cells() {
            writeln!(formatter, "  {cell}")?;
        }
        writeln!(formatter, "{}", style(messages::LABEL_TOKENS).bold())?;
        writeln!(
            formatter,
            "  {} {:.1}",
            messages::LABEL_TOKENS_PER_CELL,
            self.analyzed.average_tokens()
        )?;
        let units: Vec<&str> = self.analyzed.units().units().map(String::as_str).collect();
        writeln!(
            formatter,
            "  {} {}",
            messages::LABEL_LEARNED_UNITS,
            units.join(VALUE_SEPARATOR)
        )?;
        let top_tokens = self.analyzed.top_tokens(TOP_TOKENS_SHOWN);
        writeln!(
            formatter,
            "  {} {}",
            messages::LABEL_FREQUENT_TOKENS,
            counts(&top_tokens, TOP_TOKENS_SHOWN)
        )
    }
}

pub struct ApplySummary<'a> {
    pub report: &'a PlanReport,
    pub output: &'a Path,
    pub report_path: &'a Path,
}

impl ApplySummary<'_> {
    fn recipe(formatter: &mut fmt::Formatter<'_>, report: &ApplyReport) -> fmt::Result {
        let name_width = widest(report.steps.iter().map(|step| step.column.as_str()));
        for step in &report.steps {
            let problems: Vec<String> = step
                .statuses
                .iter()
                .filter(|(status, _)| status.needs_attention())
                .map(|(status, tally)| format!("{} {}", tally.rows, status.label()))
                .collect();
            write!(
                formatter,
                "  {:<name_width$}  {} {:>NUMBER_WIDTH$}  {} {}",
                step.column,
                messages::LABEL_COVERAGE,
                percent(step.coverage),
                step.rows_with(FieldStatus::NotMentioned),
                FieldStatus::NotMentioned.label(),
            )?;
            if let Some(source) = &step.reads {
                write!(
                    formatter,
                    "  {} {source}, {} {}",
                    messages::READ_FROM,
                    step.rows_read(),
                    messages::ROWS
                )?;
            }
            let corrected = step.rows_with(FieldStatus::Corrected);
            if corrected > 0 {
                write!(
                    formatter,
                    "  {corrected} {}",
                    FieldStatus::Corrected.label()
                )?;
            }
            writeln!(formatter, "  {}", style(problems.join(", ")).yellow())?;
        }
        writeln!(
            formatter,
            "{}: {}",
            messages::LABEL_RESIDUAL_ROWS,
            report.residual.non_empty_rows
        )?;
        let short_rows = &report.ragged_rows.missing_fields;
        if short_rows.rows > 0 {
            formatter.writeln_labeled(messages::LABEL_SHORT_ROWS, example_rows(short_rows))?;
        }
        if report.has_warnings() {
            writeln!(
                formatter,
                "{}",
                style(messages::LABEL_WARNINGS).yellow().bold()
            )?;
            for warning in &report.warnings {
                writeln!(formatter, "  {warning}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Display for ApplySummary<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let report = self.report;
        formatter.writeln_labeled(messages::LABEL_ROWS, report.rows)?;
        formatter.writeln_labeled(messages::LABEL_OUTPUT, self.output.display())?;
        formatter.writeln_labeled(messages::LABEL_REPORT, self.report_path.display())?;
        write!(
            formatter,
            "{}",
            PreparationLines::of_report(&report.reading)
        )?;
        let several = report.recipes.len() > 1;
        for recipe in &report.recipes {
            if several {
                formatter.writeln_labeled(messages::LABEL_RECIPE, style(&recipe.recipe).bold())?;
            }
            Self::recipe(formatter, recipe)?;
        }
        Ok(())
    }
}

pub struct EvaluationSummary<'a> {
    pub report: &'a EvaluationReport,
    pub min_row_accuracy: f64,
}

impl EvaluationSummary<'_> {
    const MISMATCHES_SHOWN: usize = 20;
}

impl fmt::Display for EvaluationSummary<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let report = self.report;
        formatter.writeln_labeled(messages::LABEL_ROWS, report.rows)?;
        let name_width = widest(report.columns.iter().map(|column| column.column.as_str()));
        for column in &report.columns {
            write!(
                formatter,
                "  {:<name_width$}  {:>NUMBER_WIDTH$}",
                column.column,
                percent(column.accuracy)
            )?;
            if !column.produced {
                write!(
                    formatter,
                    "  {}",
                    style(messages::LABEL_NOT_PRODUCED).yellow()
                )?;
            }
            writeln!(formatter)?;
        }
        let row_accuracy = format!(
            "{}: {} ({} {})",
            messages::LABEL_ROW_ACCURACY,
            percent(report.row_accuracy),
            messages::LABEL_MINIMUM,
            percent(self.min_row_accuracy)
        );
        let row_accuracy = if report.meets(self.min_row_accuracy) {
            style(row_accuracy).green()
        } else {
            style(row_accuracy).red()
        };
        writeln!(formatter, "{}", row_accuracy.bold())?;
        if report.mismatches.is_empty() {
            return Ok(());
        }
        writeln!(formatter, "{}", style(messages::LABEL_MISMATCHES).bold())?;
        for mismatch in report.mismatches.iter().take(Self::MISMATCHES_SHOWN) {
            writeln!(
                formatter,
                "  {} {} · {}: {} \"{}\", {} \"{}\"  ({})",
                messages::LABEL_LINE,
                mismatch.line,
                mismatch.column,
                messages::LABEL_EXPECTED,
                mismatch.expected,
                messages::LABEL_ACTUAL,
                mismatch.actual,
                style(&mismatch.original).dim()
            )?;
        }
        let hidden = report
            .mismatches
            .len()
            .saturating_sub(Self::MISMATCHES_SHOWN);
        if hidden > 0 {
            writeln!(formatter, "  … {hidden} {}", messages::LABEL_MORE)?;
        }
        Ok(())
    }
}

pub struct FolderCheckView<'a> {
    pub folder: &'a CsvFolder,
    pub checks: &'a [FileCheck],
}

impl FolderCheckView<'_> {
    fn recipes_of(from: &Option<String>) -> String {
        match from {
            Some(file) => format!("{} {file}", messages::RECIPES_OF),
            None => messages::ITS_OWN_RECIPES.to_string(),
        }
    }

    fn describe(check: &FileCheck) -> String {
        match check {
            FileCheck::Accepted => style(messages::CHECK_ACCEPTED).green().to_string(),
            FileCheck::InProgress => messages::CHECK_IN_PROGRESS.to_string(),
            FileCheck::Unreadable(problem) => format!(
                "{}: {}",
                style(messages::CHECK_UNREADABLE).red(),
                problem.summary
            ),
            FileCheck::ReadingDoesNotFit { findings } => {
                let reasons: String = findings
                    .iter()
                    .map(|finding| format!("\n      {}", style(finding).dim()))
                    .collect();
                format!(
                    "{}{reasons}",
                    style(messages::CHECK_READING_DOES_NOT_FIT).yellow()
                )
            }
            FileCheck::UnknownColumns => {
                style(messages::CHECK_UNKNOWN_COLUMNS).yellow().to_string()
            }
            FileCheck::Ready { from } => format!(
                "{}: {} {}",
                style(messages::CHECK_READY).cyan(),
                Self::recipes_of(from),
                messages::RAN_WITHOUT_WARNINGS
            ),
            FileCheck::NeedsReview { from, columns } => {
                let names: Vec<&str> = columns
                    .iter()
                    .map(|review| review.column.as_str())
                    .collect();
                let reasons: String = columns
                    .iter()
                    .flat_map(|review| &review.warnings)
                    .map(|warning| format!("\n      {}", style(warning).dim()))
                    .collect();
                format!(
                    "{} {}: {} {}{reasons}",
                    style(messages::CHECK_REVIEW).yellow(),
                    names.join(", "),
                    Self::checks_of(from),
                    messages::DID_NOT_FIT
                )
            }
        }
    }

    fn checks_of(from: &Option<String>) -> String {
        match from {
            Some(file) => format!("{} {file}", messages::CHECKS_OF),
            None => messages::ITS_OWN_CHECKS.to_string(),
        }
    }
}

impl fmt::Display for FolderCheckView<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let folder = self.folder;
        formatter.writeln_labeled(messages::LABEL_FOLDER, folder.directory.display())?;
        formatter.writeln_labeled(
            messages::LABEL_ACCEPTED,
            format!(
                "{} {} {}",
                folder.accepted(),
                messages::OF,
                folder.files.len()
            ),
        )?;
        let names: Vec<String> = folder.files.iter().map(|file| file.name()).collect();
        let name_width = widest(names.iter().map(String::as_str));
        for (name, check) in names.iter().zip(self.checks) {
            writeln!(
                formatter,
                "  {name:<name_width$}  {}",
                Self::describe(check)
            )?;
        }
        Ok(())
    }
}

/// What applying a folder did with one of its files.
pub enum FolderApplyLine {
    Written {
        name: String,
        output: PathBuf,
        rows: usize,
        warnings: usize,
    },
    NothingToWrite {
        name: String,
    },
    NotAccepted {
        name: String,
        state: FileState,
    },
}

impl FolderApplyLine {
    pub fn has_warnings(&self) -> bool {
        matches!(self, Self::Written { warnings, .. } if *warnings > 0)
    }

    fn name(&self) -> &str {
        match self {
            Self::Written { name, .. }
            | Self::NothingToWrite { name }
            | Self::NotAccepted { name, .. } => name,
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::Written {
                output,
                rows,
                warnings,
                ..
            } => {
                let written = format!("{rows} {} {}", messages::ROWS_WRITTEN_TO, output.display());
                if *warnings == 0 {
                    written
                } else {
                    let warned = format!("{warnings} {}", messages::LABEL_WARNINGS.to_lowercase());
                    format!("{written}{VALUE_SEPARATOR}{}", style(warned).yellow())
                }
            }
            Self::NothingToWrite { .. } => messages::NOTHING_TO_WRITE.to_string(),
            Self::NotAccepted { state, .. } => format!(
                "{} ({})",
                style(messages::SKIPPED_NOT_ACCEPTED).yellow(),
                state_label(*state)
            ),
        }
    }
}

fn state_label(state: FileState) -> &'static str {
    match state {
        FileState::New => messages::STATE_NEW,
        FileState::InProgress => messages::CHECK_IN_PROGRESS,
        FileState::Accepted => messages::CHECK_ACCEPTED,
        FileState::Changed => messages::STATE_CHANGED,
    }
}

pub struct FolderApplySummary<'a> {
    pub lines: &'a [FolderApplyLine],
}

impl fmt::Display for FolderApplySummary<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name_width = widest(self.lines.iter().map(FolderApplyLine::name));
        for line in self.lines {
            writeln!(
                formatter,
                "  {:<name_width$}  {}",
                line.name(),
                line.describe()
            )?;
        }
        Ok(())
    }
}
