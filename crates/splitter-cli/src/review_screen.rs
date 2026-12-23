use crate::messages;
use crate::render::{LabeledWrite, TOP_TOKENS_SHOWN, VALUE_SEPARATOR, counts, percent};
use console::{Alignment, style};
use splitter_core::{
    FieldOutcome, FieldStatus, PatternStats, Preview, Recipe, ReviewSession, RuleDraft, Span, Step,
    VocabularyEntry,
};
use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;

const TOP_VALUES_SHOWN: usize = 6;
const MAX_CELL_WIDTH: usize = 30;
const ELLIPSIS: &str = "…";
const MARK_OPEN: &str = "⟦";
const MARK_CLOSE: &str = "⟧";

fn marked(text: &str) -> String {
    if console::colors_enabled() {
        style(text).cyan().bold().underlined().to_string()
    } else {
        format!("{MARK_OPEN}{text}{MARK_CLOSE}")
    }
}

fn highlighted(cell: &str, spans: &[Span]) -> String {
    let mut ordered = spans.to_vec();
    ordered.sort_by_key(|span| span.start);
    let mut text = String::new();
    let mut position = 0;
    for span in ordered {
        if span.start < position {
            continue;
        }
        text.push_str(&cell[position..span.start]);
        text.push_str(&marked(&cell[span.clone()]));
        position = span.end;
    }
    text.push_str(&cell[position..]);
    text
}

pub struct ReviewSummary<'a> {
    pub recipe: &'a Recipe,
    pub recipe_path: &'a Path,
    pub decisions: usize,
    pub log_path: Option<&'a Path>,
}

impl fmt::Display for ReviewSummary<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.writeln_labeled(messages::RECIPE_SAVED, self.recipe_path.display())?;
        formatter.writeln_labeled(messages::LABEL_STEPS, self.recipe.steps.len())?;
        formatter.writeln_labeled(messages::LABEL_DECISIONS, self.decisions)?;
        if let Some(log_path) = self.log_path {
            formatter.writeln_labeled(messages::LABEL_DECISION_LOG, log_path.display())?;
        }
        Ok(())
    }
}

pub struct StatsLine<'a>(pub &'a PatternStats);

impl fmt::Display for StatsLine<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let stats = self.0;
        write!(
            formatter,
            "{} {}{VALUE_SEPARATOR}{} {}{VALUE_SEPARATOR}{} {}{VALUE_SEPARATOR}{} {}",
            messages::LABEL_COVERAGE,
            percent(stats.coverage),
            messages::LABEL_UNIQUE,
            percent(stats.uniqueness),
            stats.distinct_values,
            messages::LABEL_DISTINCT,
            stats.ambiguous_rows,
            FieldStatus::Ambiguous.label(),
        )?;
        let optional_counts = [
            (stats.out_of_range_rows, FieldStatus::OutOfRange),
            (stats.corrected_rows, FieldStatus::Corrected),
        ];
        for (rows, status) in optional_counts.into_iter().filter(|(rows, _)| *rows > 0) {
            write!(formatter, "{VALUE_SEPARATOR}{rows} {}", status.label())?;
        }
        for claim in &stats.shared_claims {
            let note = format!(
                "{} {} {} {} {}",
                messages::SHARED_CLAIM,
                claim.column,
                messages::IN,
                claim.rows,
                messages::ROWS
            );
            write!(formatter, "\n  {}", style(note).yellow())?;
        }
        Ok(())
    }
}

pub struct ReviewScreen<'a> {
    session: &'a ReviewSession,
}

impl<'a> ReviewScreen<'a> {
    pub fn new(session: &'a ReviewSession) -> Self {
        Self { session }
    }

    fn write_hint(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(hint) = self.session.residual_hint() else {
            return Ok(());
        };
        let banner = format!(
            "{} ({} {}, {} \"{}\")",
            messages::HINT_RESIDUAL,
            percent(hint.non_empty_share),
            messages::OF_ROWS,
            messages::FOR_EXAMPLE,
            hint.examples.join("\", \""),
        );
        writeln!(formatter, "{}", style(banner).yellow().bold())
    }

    fn write_proposal(&self, formatter: &mut fmt::Formatter<'_>, draft: &RuleDraft) -> fmt::Result {
        let stats = draft.stats();
        writeln!(
            formatter,
            "{}{VALUE_SEPARATOR}{} {}{VALUE_SEPARATOR}{}{VALUE_SEPARATOR}{}    {}",
            style(messages::LABEL_PROPOSAL).bold(),
            self.session.queue_len(),
            messages::LABEL_OPEN,
            style(draft.kind().label().to_uppercase()).bold(),
            draft.proposer(),
            StatsLine(stats),
        )?;
        formatter.write_labeled(messages::LABEL_PATTERN, draft.display())?;
        if draft.is_edited() {
            write!(formatter, " {}", style(messages::LABEL_EDITED).yellow())?;
        }
        writeln!(formatter)?;
        if let Some(fill) = self.session.rows_with_source() {
            let reads = format!(
                "{} ({} {} {} {} {})",
                fill.column,
                messages::FILLED_IN,
                fill.filled,
                messages::OF,
                fill.rows,
                messages::ROWS
            );
            formatter.writeln_labeled(messages::LABEL_READS, reads)?;
        }
        let rule = draft.step().rule();
        if let Ok(pattern) = rule.effective_pattern() {
            formatter.writeln_labeled(messages::LABEL_REGEX, style(pattern).dim())?;
        }
        if let Some(unless) = &rule.unless {
            formatter.writeln_labeled(messages::LABEL_UNLESS, unless)?;
        }
        let settings = Self::settings(draft.step());
        if !settings.is_empty() {
            formatter.writeln_labeled(messages::LABEL_SETTINGS, settings.join(VALUE_SEPARATOR))?;
        }
        let top_values = counts(&stats.top_values, TOP_VALUES_SHOWN);
        formatter.writeln_labeled(messages::LABEL_TOP, top_values)?;
        writeln!(formatter, "{}", style(messages::LABEL_EXAMPLES).bold())?;
        for example in &stats.examples {
            writeln!(
                formatter,
                "  {}  →  {}",
                highlighted(&example.cell, &example.spans),
                example.value
            )?;
        }
        if !stats.non_matching.is_empty() {
            writeln!(formatter, "{}", style(messages::LABEL_NO_MATCH).bold())?;
            for cell in &stats.non_matching {
                writeln!(formatter, "  {}", style(cell).dim())?;
            }
        }
        let corrections: Vec<String> = self
            .session
            .corrections()
            .unwrap_or_default()
            .iter()
            .filter(|entry| entry.kept)
            .map(|entry| {
                let correction = &entry.correction;
                format!(
                    "{} {} {} ({})",
                    correction.written,
                    messages::READ_AS,
                    correction.value,
                    correction.rows
                )
            })
            .collect();
        if !corrections.is_empty() {
            formatter.writeln_labeled(
                messages::LABEL_CORRECTIONS,
                corrections.join(VALUE_SEPARATOR),
            )?;
        }
        let alternatives = self.session.alternatives();
        if !alternatives.is_empty() {
            let displays: Vec<&str> = alternatives
                .iter()
                .map(|alternative| alternative.candidate.display.as_str())
                .collect();
            formatter
                .writeln_labeled(messages::LABEL_ALTERNATIVES, displays.join(VALUE_SEPARATOR))?;
        }
        Ok(())
    }

    fn settings(step: &Step) -> Vec<String> {
        let Step::ExtractValue(extraction) = step else {
            return Vec::new();
        };
        let mut settings = Vec::new();
        if let Some(range) = extraction.range {
            settings.push(format!(
                "{} {} – {}",
                messages::LABEL_RANGE,
                range.min,
                range.max
            ));
        }
        if extraction.on_multiple != Default::default() {
            settings.push(format!(
                "{} {}",
                messages::LABEL_ON_MULTIPLE,
                extraction.on_multiple.label()
            ));
        }
        if !extraction.missing_value.is_empty() {
            settings.push(format!(
                "{} \"{}\"",
                messages::LABEL_MISSING_VALUE,
                extraction.missing_value
            ));
        }
        settings
    }

    fn write_residual(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let summary = self.session.residual_summary();
        let non_empty = percent(summary.non_empty_share);
        let non_empty = format!("{non_empty} {}", messages::OF_ROWS_NON_EMPTY);
        formatter.write_labeled(messages::LABEL_RESIDUAL, non_empty)?;
        match self.session.residual_share_if_accepted() {
            Some(share) => writeln!(formatter, " → {} {}", percent(share), messages::IF_ACCEPTED),
            None => {
                let leftovers = counts(&summary.top_tokens, TOP_TOKENS_SHOWN);
                writeln!(formatter)?;
                formatter.writeln_labeled(messages::LABEL_LEFTOVERS, leftovers)
            }
        }
    }
}

impl fmt::Display for ReviewScreen<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_hint(formatter)?;
        match self.session.current() {
            Some(draft) => self.write_proposal(formatter, draft)?,
            None => writeln!(formatter, "{}", style(messages::NO_MORE_PROPOSALS).bold())?,
        }
        self.write_residual(formatter)
    }
}

pub struct VocabularyList<'a> {
    entries: &'a [VocabularyEntry],
    kept: &'a BTreeSet<usize>,
}

impl<'a> VocabularyList<'a> {
    const KEPT: &'static str = "[x]";
    const DROPPED: &'static str = "[ ]";
    const NUMBER_WIDTH: usize = 3;

    pub fn new(entries: &'a [VocabularyEntry], kept: &'a BTreeSet<usize>) -> Self {
        Self { entries, kept }
    }
}

impl fmt::Display for VocabularyList<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, entry) in self.entries.iter().enumerate() {
            let marker = if self.kept.contains(&index) {
                Self::KEPT
            } else {
                Self::DROPPED
            };
            writeln!(
                formatter,
                "  {:>width$} {marker} {} ({})",
                index + 1,
                entry.value,
                entry.rows,
                width = Self::NUMBER_WIDTH
            )?;
        }
        Ok(())
    }
}

pub struct PreviewTable<'a>(pub &'a Preview);

impl PreviewTable<'_> {
    const COLUMN_GAP: &'static str = "  ";

    fn cell(text: &str, width: usize) -> String {
        console::pad_str(text, width, Alignment::Left, Some(ELLIPSIS)).into_owned()
    }
}

impl fmt::Display for PreviewTable<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let preview = self.0;
        let read_column = preview.rule_reads.as_deref();
        let mut header = vec![read_column.unwrap_or(messages::LABEL_ORIGINAL).to_string()];
        header.extend(preview.columns.iter().cloned());
        header.push(messages::LABEL_PROPOSED.to_string());
        header.push(match read_column {
            Some(column) => format!("{} {column}", messages::LEFT_IN),
            None => preview.residual_column.clone(),
        });
        let rows: Vec<Vec<String>> = preview
            .rows
            .iter()
            .map(|row| {
                let mut cells = vec![row.read_text().to_string()];
                cells.extend(row.values.iter().map(shown_field));
                cells.push(row.proposed.as_ref().map(shown_field).unwrap_or_default());
                cells.push(row.residual.clone());
                cells
            })
            .collect();
        let proposed_index = header.len() - 2;
        let widths: Vec<usize> = (0..header.len())
            .map(|index| {
                std::iter::once(&header[index])
                    .chain(rows.iter().map(|row| &row[index]))
                    .map(|text| console::measure_text_width(text))
                    .max()
                    .unwrap_or_default()
                    .min(MAX_CELL_WIDTH)
            })
            .collect();
        let render = |cells: &[String]| -> String {
            cells
                .iter()
                .zip(&widths)
                .enumerate()
                .map(|(index, (text, width))| {
                    let padded = Self::cell(text, *width);
                    if index == proposed_index {
                        style(padded).dim().to_string()
                    } else {
                        padded
                    }
                })
                .collect::<Vec<_>>()
                .join(Self::COLUMN_GAP)
        };
        writeln!(formatter, "{}", style(render(&header)).bold())?;
        for row in &rows {
            writeln!(formatter, "{}", render(row))?;
        }
        Ok(())
    }
}

/// A value as `apply` writes it, with the status named where several values left it empty.
fn shown_field(field: &FieldOutcome) -> String {
    if field.is_ambiguous() {
        format!("[{}]", FieldStatus::Ambiguous.label())
    } else {
        field.value.clone()
    }
}
