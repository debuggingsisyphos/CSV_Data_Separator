use crate::messages;
use console::style;
use splitter_core::{
    AnalyzedSample, ApplyReport, ColumnSample, CsvSource, EvaluationReport, FieldStatus,
    PlanReport, SourceProfile, ValueCount,
};
use std::fmt;
use std::path::Path;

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

pub struct InspectView<'a> {
    pub source: &'a CsvSource,
    pub profile: &'a SourceProfile,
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
        formatter.writeln_labeled(messages::LABEL_DELIMITER, dialect.delimiter_label())?;
        formatter.writeln_labeled(messages::LABEL_ROWS, self.profile.rows)?;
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
            writeln!(
                formatter,
                "  {:<name_width$}  {} {:>NUMBER_WIDTH$}  {} {}  {}",
                step.column,
                messages::LABEL_COVERAGE,
                percent(step.coverage),
                step.rows_with(FieldStatus::NotMentioned),
                FieldStatus::NotMentioned.label(),
                style(problems.join(", ")).yellow(),
            )?;
        }
        writeln!(
            formatter,
            "{}: {}",
            messages::LABEL_RESIDUAL_ROWS,
            report.residual.non_empty_rows
        )?;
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
