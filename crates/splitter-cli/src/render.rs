use crate::messages;
use console::style;
use splitter_core::{ApplyReport, ColumnSample, CsvSource, FieldStatus, SourceProfile};
use std::fmt;
use std::path::Path;

const PERCENT: f64 = 100.0;

pub fn percent(share: f64) -> String {
    format!("{:.1} %", share * PERCENT)
}

fn share(part: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        part as f64 / total as f64
    }
}

pub struct InspectView<'a> {
    pub source: &'a CsvSource,
    pub profile: &'a SourceProfile,
    pub sample: Option<&'a ColumnSample>,
}

impl fmt::Display for InspectView<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let dialect = self.source.dialect();
        writeln!(
            formatter,
            "{:<10} {}",
            messages::LABEL_FILE,
            self.source.file_name()
        )?;
        writeln!(
            formatter,
            "{:<10} {}",
            messages::LABEL_ENCODING,
            dialect.encoding.label()
        )?;
        writeln!(
            formatter,
            "{:<10} {}",
            messages::LABEL_DELIMITER,
            dialect.delimiter_label()
        )?;
        writeln!(
            formatter,
            "{:<10} {}",
            messages::LABEL_ROWS,
            self.profile.rows
        )?;
        writeln!(formatter, "{}", style(messages::LABEL_COLUMNS).bold())?;
        let name_width = self
            .profile
            .columns
            .iter()
            .map(|column| column.name.chars().count())
            .max()
            .unwrap_or_default();
        for column in &self.profile.columns {
            writeln!(
                formatter,
                "  {:<name_width$}  {:>8}  {}",
                column.name,
                column.filled_rows,
                percent(share(column.filled_rows, self.profile.rows)),
            )?;
        }
        if let Some(sample) = self.sample {
            writeln!(
                formatter,
                "{} '{}'",
                style(messages::LABEL_SAMPLE_VALUES).bold(),
                sample.column()
            )?;
            for cell in sample.cells() {
                writeln!(formatter, "  {cell}")?;
            }
        }
        Ok(())
    }
}

pub struct ApplySummary<'a> {
    pub report: &'a ApplyReport,
    pub output: &'a Path,
    pub report_path: &'a Path,
}

impl fmt::Display for ApplySummary<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let report = self.report;
        writeln!(formatter, "{:<8} {}", messages::LABEL_ROWS, report.rows)?;
        writeln!(
            formatter,
            "{:<8} {}",
            messages::LABEL_OUTPUT,
            self.output.display()
        )?;
        writeln!(
            formatter,
            "{:<8} {}",
            messages::LABEL_REPORT,
            self.report_path.display()
        )?;
        let name_width = report
            .steps
            .iter()
            .map(|step| step.column.chars().count())
            .max()
            .unwrap_or_default();
        for step in &report.steps {
            let problems: Vec<String> = step
                .statuses
                .iter()
                .filter(|(status, _)| status.needs_attention())
                .map(|(status, tally)| format!("{} {}", tally.rows, status.label()))
                .collect();
            writeln!(
                formatter,
                "  {:<name_width$}  {} {:>8}  {} {}  {}",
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
