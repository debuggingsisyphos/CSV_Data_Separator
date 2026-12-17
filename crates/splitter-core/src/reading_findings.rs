use crate::csv_source::{CsvSource, ExampleRows, RecordWidth, SourceRecord, TextEncoding};
use crate::error::Result;
use crate::normalize::{HiddenCharacter, NormalizeOp};
use crate::preparation::PreparationRule;
use crate::reading::{Delimiter, ReadingSettings, RowNumber};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Something about how a file reads that looks off, found over the whole file, with what fixes
/// it in splitter or, where splitter cannot repair it safely, advice.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadingFinding {
    pub kind: FindingKind,
    /// The cells or rows that show it, by their line in the file.
    pub rows: ExampleRows,
    /// The data rows that show it, counted from 0 below the header.
    pub data_rows: Vec<usize>,
    pub remedy: Option<Remedy>,
}

impl ReadingFinding {
    /// What looks off in the file as it is read and prepared now.
    pub fn all_in(source: &CsvSource) -> Result<Vec<Self>> {
        let mut search = FindingSearch::new(source);
        for (data_row, record) in source.source_records().enumerate() {
            search.look_at(data_row, &record?);
        }
        let mut findings = search.into_findings()?;
        findings.extend(Self::other_delimiter(source));
        findings.extend(Self::rules_for_missing_columns(source));
        findings.sort_by(|one, other| one.kind.cmp(&other.kind));
        Ok(findings)
    }

    fn other_delimiter(source: &CsvSource) -> Option<Self> {
        let delimiter = Delimiter::try_from(source.probable_other_delimiter()?).ok()?;
        Some(Self {
            kind: FindingKind::OtherDelimiter(delimiter),
            rows: ExampleRows::default(),
            data_rows: Vec::new(),
            remedy: Some(Remedy::Delimiter(delimiter)),
        })
    }

    fn rules_for_missing_columns(source: &CsvSource) -> Vec<Self> {
        let missing: BTreeSet<&String> = source
            .reading()
            .prepare
            .iter()
            .flat_map(|rule| rule.scope.named_columns())
            .filter(|column| !source.headers().contains(column))
            .collect();
        missing
            .into_iter()
            .map(|column| Self {
                kind: FindingKind::RuleForMissingColumn(column.clone()),
                rows: ExampleRows::default(),
                data_rows: Vec::new(),
                remedy: None,
            })
            .collect()
    }

    /// The advice for findings splitter cannot repair by itself.
    pub fn advice(&self) -> Option<&'static str> {
        match self.kind {
            FindingKind::ExtraFields => Some(
                "a value holds the delimiter without quotes around it, or the file mixes \
                 delimiters; splitter cannot tell which fields belong together, so fix those \
                 lines at the source in a text editor, not in Excel, or leave them out",
            ),
            FindingKind::QuoteNotClosed => Some(
                "a quote opens a value and never closes, so the following rows are read into \
                 it; close the quote at the source, or read quotes as plain characters",
            ),
            FindingKind::RepeatedHeader => {
                Some("a second table may start there; cut the file in two at the source")
            }
            FindingKind::MixedEncodings => Some(
                "the other lines are not UTF-8, so the file is read as windows-1252 and these \
                 cells show Ã¼ instead of ü; save the file in one encoding at the source",
            ),
            FindingKind::RuleForMissingColumn(_) => {
                Some("rename the column in the rule, or remove the rule")
            }
            _ => None,
        }
    }
}

impl fmt::Display for ReadingFinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let counted = |one: &str, many: &str| match self.rows.rows {
            1 => format!("1 {one}"),
            count => format!("{count} {many}"),
        };
        let hold = || counted("cell holds", "cells hold");
        match &self.kind {
            FindingKind::OtherDelimiter(delimiter) => write!(
                formatter,
                "the file is read as one column but probably uses '{delimiter}' between its fields"
            ),
            FindingKind::ConvertedTwice => write!(
                formatter,
                "{} converted twice (Ã¤ instead of ä)",
                counted("cell looks", "cells look")
            ),
            FindingKind::MixedEncodings => write!(
                formatter,
                "{} UTF-8 in a file read as windows-1252: the file mixes encodings",
                counted("cell is", "cells are")
            ),
            FindingKind::UnreadableCharacters => {
                write!(
                    formatter,
                    "{} characters that could not be read (�)",
                    hold()
                )
            }
            FindingKind::Hidden(HiddenCharacter::NonBreakingSpace) => {
                write!(formatter, "{} non-breaking spaces", hold())
            }
            FindingKind::Hidden(HiddenCharacter::Invisible) => write!(
                formatter,
                "{} invisible characters (zero-width space, soft hyphen)",
                hold()
            ),
            FindingKind::Hidden(HiddenCharacter::Control) => {
                write!(formatter, "{} control characters", hold())
            }
            FindingKind::ExtraSpaces => write!(
                formatter,
                "{} spaces at the ends or several in a row",
                counted("cell has", "cells have")
            ),
            FindingKind::EmptyRowsKept => {
                write!(formatter, "{} empty", counted("row is", "rows are"))
            }
            FindingKind::ExtraFields => write!(
                formatter,
                "{} more fields than the header",
                counted("row has", "rows have")
            ),
            FindingKind::QuoteNotClosed => write!(
                formatter,
                "{} over several rows of the file",
                counted("value runs", "values run")
            ),
            FindingKind::RepeatedHeader => {
                write!(
                    formatter,
                    "{} the header",
                    counted("row repeats", "rows repeat")
                )
            }
            FindingKind::RuleForMissingColumn(column) => write!(
                formatter,
                "a preparation rule names the column '{column}', which this file lacks"
            ),
        }
    }
}

/// The kinds of findings, in the order they are listed: the reading before the cells, the cells
/// before what only advice can fix.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum FindingKind {
    /// The reading gives one column, while another delimiter splits most lines.
    OtherDelimiter(Delimiter),
    /// Cells written in UTF-8 in a file read as windows-1252, because other lines are not UTF-8.
    MixedEncodings,
    ConvertedTwice,
    UnreadableCharacters,
    QuoteNotClosed,
    ExtraFields,
    EmptyRowsKept,
    Hidden(HiddenCharacter),
    ExtraSpaces,
    RepeatedHeader,
    RuleForMissingColumn(String),
}

impl FindingKind {
    /// Whether the finding stops a file of a folder whose reading is confirmed in layer 1: what
    /// breaks the reading does; what a rule could tidy, and layer 2 shows anyway, does not.
    pub fn needs_a_look(&self) -> bool {
        !matches!(
            self,
            Self::EmptyRowsKept | Self::Hidden(_) | Self::ExtraSpaces
        )
    }
}

/// A change of the reading that repairs a finding.
#[derive(Debug, Clone, PartialEq)]
pub enum Remedy {
    Delimiter(Delimiter),
    Encoding(TextEncoding),
    /// Reading the column names from a row further down, below a title.
    HeaderRow(RowNumber),
    QuotesAsText,
    LeaveOutEmptyRows,
    LeaveOutRowsWithExtraFields,
    Rule(NormalizeOp),
}

impl Remedy {
    pub fn applied_to(&self, reading: ReadingSettings) -> ReadingSettings {
        match self {
            Self::Delimiter(delimiter) => reading.with_delimiter(*delimiter),
            Self::Encoding(encoding) => reading.with_encoding(*encoding),
            Self::HeaderRow(row) => reading.with_header_row(*row),
            Self::QuotesAsText => ReadingSettings {
                quotes_mark_fields: false,
                ..reading
            },
            Self::LeaveOutEmptyRows => ReadingSettings {
                leave_out_empty_rows: true,
                ..reading
            },
            Self::LeaveOutRowsWithExtraFields => ReadingSettings {
                leave_out_rows_with_extra_fields: true,
                ..reading
            },
            Self::Rule(op) => reading.with_rule(PreparationRule::for_all_columns(op.clone())),
        }
    }
}

impl fmt::Display for Remedy {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Delimiter(delimiter) => {
                write!(
                    formatter,
                    "read with '{delimiter}' (`--delimiter '{delimiter}'`)"
                )
            }
            Self::Encoding(encoding) => {
                write!(formatter, "read as {} (`--encoding {0}`)", encoding.label())
            }
            Self::HeaderRow(row) => {
                write!(
                    formatter,
                    "read the column names from row {row} (`--header-row {row}`)"
                )
            }
            Self::QuotesAsText => formatter.write_str("read quotes as text (`--no-quotes`)"),
            Self::LeaveOutEmptyRows => formatter.write_str("leave out empty rows"),
            Self::LeaveOutRowsWithExtraFields => formatter
                .write_str("leave these rows out, counted and listed (`--leave-out-extra-fields`)"),
            Self::Rule(op) => write!(formatter, "{op} (`--prepare {}`)", op.flag_name()),
        }
    }
}

/// One pass over the records that notes each finding where it shows.
struct FindingSearch<'a> {
    source: &'a CsvSource,
    found: BTreeMap<FindingKind, (ExampleRows, Vec<usize>)>,
    data_row: usize,
}

impl<'a> FindingSearch<'a> {
    const LINE_LABEL: &'static str = "line";
    const TWO_SPACES: &'static str = "  ";

    fn new(source: &'a CsvSource) -> Self {
        Self {
            source,
            found: BTreeMap::new(),
            data_row: 0,
        }
    }

    fn look_at(&mut self, data_row: usize, record: &SourceRecord) {
        self.data_row = data_row;
        let line = record.line;
        let encoding = self.source.dialect().encoding;
        let read_as_utf8 = encoding == TextEncoding::Utf8;
        let read_as_windows_1252 = encoding == TextEncoding::Windows1252;
        for (column, cell) in self.source.headers().iter().zip(&record.fields) {
            let at = || format!("{} {line}, {column}", Self::LINE_LABEL);
            let in_utf8 = TextEncoding::looks_converted_twice(cell);
            let converted_twice = read_as_utf8 && in_utf8;
            if converted_twice {
                self.note(FindingKind::ConvertedTwice, at());
            }
            if read_as_windows_1252 && in_utf8 {
                self.note(FindingKind::MixedEncodings, at());
            }
            if cell.contains(char::REPLACEMENT_CHARACTER) {
                self.note(FindingKind::UnreadableCharacters, at());
            }
            for hidden in HiddenCharacter::ALL {
                let part_of_converted_text = converted_twice && hidden == HiddenCharacter::Control;
                if hidden.is_in(cell) && !part_of_converted_text {
                    self.note(FindingKind::Hidden(hidden), at());
                }
            }
            if cell.trim() != cell || cell.contains(Self::TWO_SPACES) {
                self.note(FindingKind::ExtraSpaces, at());
            }
        }
        let at = || format!("{} {line}", Self::LINE_LABEL);
        if record.fields.iter().all(|cell| cell.trim().is_empty()) {
            self.note(FindingKind::EmptyRowsKept, at());
        }
        if record.width == RecordWidth::ExtraFields {
            self.note(FindingKind::ExtraFields, at());
        }
        if self.holds_rows_of_the_file(record) {
            self.note(FindingKind::QuoteNotClosed, at());
        }
        if self.repeats_header(record) {
            self.note(FindingKind::RepeatedHeader, at());
        }
    }

    /// A value with a line break whose lines split into as many fields as the header has: a
    /// quote that never closed took the following rows into one value.
    fn holds_rows_of_the_file(&self, record: &SourceRecord) -> bool {
        let columns = self.source.headers().len();
        let delimiter = char::from(self.source.dialect().delimiter);
        let is_row = |line: &str| line.split(delimiter).count() >= columns;
        self.source.reading().quotes_mark_fields
            && columns > 1
            && record
                .fields
                .iter()
                .any(|cell| cell.lines().count() > 1 && cell.lines().any(is_row))
    }

    fn repeats_header(&self, record: &SourceRecord) -> bool {
        let headers = self.source.headers();
        headers.len() > 1
            && record
                .fields
                .iter()
                .zip(headers)
                .all(|(cell, header)| cell.trim() == header)
    }

    fn note(&mut self, kind: FindingKind, label: String) {
        let (examples, data_rows) = self.found.entry(kind).or_default();
        examples.add(|| label);
        if data_rows.last() != Some(&self.data_row) {
            data_rows.push(self.data_row);
        }
    }

    fn into_findings(self) -> Result<Vec<ReadingFinding>> {
        let source = self.source;
        self.found
            .into_iter()
            .map(|(kind, (rows, data_rows))| {
                Ok(ReadingFinding {
                    remedy: Self::remedy_for(&kind, source)?,
                    kind,
                    rows,
                    data_rows,
                })
            })
            .collect()
    }

    fn remedy_for(kind: &FindingKind, source: &CsvSource) -> Result<Option<Remedy>> {
        let read_as_utf8 = source.dialect().encoding == TextEncoding::Utf8;
        Ok(match kind {
            FindingKind::ConvertedTwice => Some(Remedy::Encoding(TextEncoding::Utf8Twice)),
            FindingKind::UnreadableCharacters if read_as_utf8 => {
                Some(Remedy::Encoding(TextEncoding::Windows1252))
            }
            FindingKind::UnreadableCharacters => None,
            FindingKind::Hidden(hidden) => Some(Remedy::Rule(hidden.repair())),
            FindingKind::ExtraSpaces => Some(Remedy::Rule(NormalizeOp::CollapseSpaces)),
            FindingKind::EmptyRowsKept => Some(Remedy::LeaveOutEmptyRows),
            FindingKind::QuoteNotClosed => Some(Remedy::QuotesAsText),
            FindingKind::ExtraFields => Some(
                source
                    .proposed_header_row()?
                    .map_or(Remedy::LeaveOutRowsWithExtraFields, Remedy::HeaderRow),
            ),
            FindingKind::OtherDelimiter(delimiter) => Some(Remedy::Delimiter(*delimiter)),
            FindingKind::MixedEncodings
            | FindingKind::RepeatedHeader
            | FindingKind::RuleForMissingColumn(_) => None,
        })
    }
}

/// The characters of the cells as read beyond plain letters, digits, ASCII punctuation and the
/// space, with how often each occurs in which column. Letters with accents and of other alphabets
/// are kept apart, so that umlauts do not crowd the list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CharacterInventory {
    pub unusual: BTreeMap<char, CharacterCount>,
    pub letters: BTreeMap<char, CharacterCount>,
}

impl CharacterInventory {
    pub fn of(source: &CsvSource) -> Result<Self> {
        let mut inventory = Self::default();
        for record in source.records_as_read() {
            for (column, cell) in source.headers().iter().zip(&record?.fields) {
                for character in cell.chars().filter(|&character| !Self::is_plain(character)) {
                    let counts = if character.is_alphabetic() {
                        &mut inventory.letters
                    } else {
                        &mut inventory.unusual
                    };
                    counts.entry(character).or_default().add(column);
                }
            }
        }
        Ok(inventory)
    }

    fn is_plain(character: char) -> bool {
        character.is_ascii_alphanumeric() || character.is_ascii_punctuation() || character == ' '
    }

    /// The unusual characters, the most frequent first.
    pub fn by_frequency(&self) -> Vec<(char, &CharacterCount)> {
        let mut listed: Vec<(char, &CharacterCount)> = self
            .unusual
            .iter()
            .map(|(&character, count)| (character, count))
            .collect();
        listed.sort_by_key(|(_, count)| std::cmp::Reverse(count.total));
        listed
    }

    /// The unusual characters that are not among those seen elsewhere.
    pub fn unusual_besides(&self, seen: &BTreeSet<char>) -> Vec<char> {
        self.unusual
            .keys()
            .filter(|character| !seen.contains(character))
            .copied()
            .collect()
    }

    /// How a character is named in lists, such as `U+00A0`.
    pub fn code_point(character: char) -> String {
        format!("U+{:04X}", u32::from(character))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CharacterCount {
    pub total: usize,
    pub by_column: BTreeMap<String, usize>,
}

impl CharacterCount {
    fn add(&mut self, column: &str) {
        self.total += 1;
        match self.by_column.get_mut(column) {
            Some(count) => *count += 1,
            None => {
                self.by_column.insert(column.to_string(), 1);
            }
        }
    }
}
