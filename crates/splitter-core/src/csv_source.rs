use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use crate::preparation::{CellPosition, ChangeIndex, Preparation, PreparationRule};
use crate::problem::{Problem, ProblemKind};
use crate::profile::ColumnProfile;
use crate::reading::{ReadingSettings, RowNumber};
use crate::recipe::InputSettings;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextEncoding {
    #[serde(rename = "utf-8")]
    Utf8,
    #[serde(rename = "windows-1252")]
    Windows1252,
    /// UTF-8 that was read as windows-1252 and saved as UTF-8 again (`Ã¤` for `ä`), read repaired.
    #[serde(rename = "utf-8-twice")]
    Utf8Twice,
    /// Excel's "Unicode text"; recognized by its byte order mark.
    #[serde(rename = "utf-16le")]
    Utf16Le,
    #[serde(rename = "utf-16be")]
    Utf16Be,
}

impl TextEncoding {
    const LATIN_1_CONTROLS: std::ops::RangeInclusive<u8> = 0x80..=0x9F;
    pub const ALL: [Self; 5] = [
        Self::Utf8,
        Self::Windows1252,
        Self::Utf8Twice,
        Self::Utf16Le,
        Self::Utf16Be,
    ];
    const UTF8_BOM: &'static [u8] = &[0xEF, 0xBB, 0xBF];
    const UTF16LE_BOM: &'static [u8] = &[0xFF, 0xFE];
    const UTF16BE_BOM: &'static [u8] = &[0xFE, 0xFF];

    pub fn detect(bytes: &[u8]) -> Self {
        if bytes.starts_with(Self::UTF16LE_BOM) {
            return Self::Utf16Le;
        }
        if bytes.starts_with(Self::UTF16BE_BOM) {
            return Self::Utf16Be;
        }
        match std::str::from_utf8(Self::without_bom(bytes)) {
            Ok(_) => Self::Utf8,
            Err(_) => Self::Windows1252,
        }
    }

    pub fn decode(self, mut bytes: Vec<u8>) -> String {
        match self {
            Self::Utf8 => {
                if bytes.starts_with(Self::UTF8_BOM) {
                    bytes.drain(..Self::UTF8_BOM.len());
                }
                String::from_utf8(bytes)
                    .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
            }
            Self::Windows1252 => encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(&bytes)
                .0
                .into_owned(),
            Self::Utf8Twice => {
                let once = Self::Utf8.decode(bytes);
                let (original, _) = Self::bytes_before_second_conversion(&once);
                String::from_utf8_lossy(&original).into_owned()
            }
            Self::Utf16Le => encoding_rs::UTF_16LE
                .decode_with_bom_removal(&bytes)
                .0
                .into_owned(),
            Self::Utf16Be => encoding_rs::UTF_16BE
                .decode_with_bom_removal(&bytes)
                .0
                .into_owned(),
        }
    }

    /// True when UTF-8 text was converted a second time: written back as windows-1252 or
    /// Latin-1, every special character turns into valid UTF-8 again.
    pub fn looks_converted_twice(text: &str) -> bool {
        if text.is_ascii() {
            return false;
        }
        let (bytes, all_mapped) = Self::bytes_before_second_conversion(text);
        all_mapped && std::str::from_utf8(&bytes).is_ok()
    }

    /// The bytes the text was read from when they were taken for windows-1252, or for Latin-1
    /// where windows-1252 has no character: Latin-1 keeps the control characters U+0080 to
    /// U+009F, which UTF-8 converted twice that way holds (`ß` as `Ã` and U+009F). A character
    /// neither knows stays as it is, and the flag says that one did.
    fn bytes_before_second_conversion(text: &str) -> (Vec<u8>, bool) {
        let mut bytes = Vec::with_capacity(text.len());
        let mut all_mapped = true;
        let mut buffer = [0; 4];
        for character in text.chars() {
            match u8::try_from(u32::from(character)) {
                Ok(byte) if byte.is_ascii() || Self::LATIN_1_CONTROLS.contains(&byte) => {
                    bytes.push(byte)
                }
                _ => {
                    let single = character.encode_utf8(&mut buffer);
                    let (encoded, _, unmappable) = encoding_rs::WINDOWS_1252.encode(single);
                    if unmappable {
                        all_mapped = false;
                        bytes.extend_from_slice(single.as_bytes());
                    } else {
                        bytes.extend_from_slice(&encoded);
                    }
                }
            }
        }
        (bytes, all_mapped)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Windows1252 => "windows-1252",
            Self::Utf8Twice => "utf-8-twice",
            Self::Utf16Le => "utf-16le",
            Self::Utf16Be => "utf-16be",
        }
    }

    pub fn byte_order_mark() -> &'static [u8] {
        Self::UTF8_BOM
    }

    fn without_bom(bytes: &[u8]) -> &[u8] {
        bytes.strip_prefix(Self::UTF8_BOM).unwrap_or(bytes)
    }
}

impl FromStr for TextEncoding {
    type Err = String;

    fn from_str(label: &str) -> std::result::Result<Self, Self::Err> {
        match label.to_ascii_lowercase().as_str() {
            "utf-8" | "utf8" => Ok(Self::Utf8),
            "windows-1252" | "cp1252" | "latin1" | "iso-8859-1" => Ok(Self::Windows1252),
            "utf-8-twice" => Ok(Self::Utf8Twice),
            "utf-16le" | "utf16le" => Ok(Self::Utf16Le),
            "utf-16be" | "utf16be" => Ok(Self::Utf16Be),
            other => Err(format!(
                "unknown encoding '{other}' (use utf-8, windows-1252, utf-8-twice, utf-16le or utf-16be)"
            )),
        }
    }
}

/// A file that is not text, by what its first bytes say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotText {
    /// An Excel workbook: a ZIP archive (`.xlsx`) or an OLE2 compound file (`.xls`).
    Workbook,
    /// Bytes with many control characters among them.
    Binary,
}

impl NotText {
    const ZIP_START: &'static [u8] = b"PK\x03\x04";
    const OLE2_START: &'static [u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    const BYTES_INSPECTED: usize = 4096;
    const MAX_CONTROL_SHARE: f64 = 0.05;

    /// What the bytes are when they are not text; text in UTF-16 holds zero bytes and is not
    /// judged by its controls.
    pub fn of(bytes: &[u8], encoding: TextEncoding) -> Option<Self> {
        if bytes.starts_with(Self::ZIP_START) || bytes.starts_with(Self::OLE2_START) {
            return Some(Self::Workbook);
        }
        let is_utf16 = matches!(encoding, TextEncoding::Utf16Le | TextEncoding::Utf16Be);
        let inspected = &bytes[..bytes.len().min(Self::BYTES_INSPECTED)];
        let is_control = |byte: &&u8| byte.is_ascii_control() && !b"\t\r\n".contains(byte);
        let controls = inspected.iter().filter(is_control).count();
        let many_controls = crate::share(controls, inspected.len()) > Self::MAX_CONTROL_SHARE;
        (!is_utf16 && many_controls).then_some(Self::Binary)
    }
}

impl fmt::Display for NotText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Workbook => "the file is an Excel workbook, not a CSV file",
            Self::Binary => "the file does not hold text",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvDialect {
    pub delimiter: u8,
    pub encoding: TextEncoding,
}

impl CsvDialect {
    pub const CANDIDATE_DELIMITERS: [u8; 4] = *b";,\t|";

    /// The candidate that splits the header row and fits the first records best, or the
    /// preferred delimiter when none does. A delimiter that does not occur in the file is never
    /// chosen; one that leaves the header row whole is not either, so that decimal commas in a
    /// file of one column do not split it.
    pub fn detect_delimiter(
        text: &str,
        preferred: u8,
        reading: &ReadingSettings,
    ) -> (u8, DelimiterOrigin) {
        let best = Self::CANDIDATE_DELIMITERS
            .iter()
            .map(|&delimiter| DelimiterFit::measure(text, delimiter, reading))
            .filter(DelimiterFit::splits_the_table)
            .max_by(|one, other| one.ranks_against(other, preferred));
        match best {
            Some(fit) if fit.convinces() => (fit.delimiter, DelimiterOrigin::Detected),
            Some(fit) => (fit.delimiter, DelimiterOrigin::Assumed),
            None => (preferred, DelimiterOrigin::Assumed),
        }
    }

    pub fn delimiter_label(&self) -> String {
        match self.delimiter {
            b'\t' => "\\t".to_string(),
            other => (other as char).to_string(),
        }
    }
}

/// How the delimiter of a reading came about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DelimiterOrigin {
    /// Set in the reading.
    #[default]
    Chosen,
    /// Found in the file: most of its first records agree on the fields it gives.
    Detected,
    /// Taken for want of a convincing candidate: the best of weak ones, or the preferred
    /// delimiter when no candidate occurs.
    Assumed,
}

/// How well a candidate delimiter fits the first records of a file.
#[derive(Debug, Clone, Copy)]
struct DelimiterFit {
    delimiter: u8,
    /// The most frequent number of fields among the records it splits.
    field_count: usize,
    /// The share of records with that number of fields.
    agreeing_share: f64,
    /// The share of records it splits at all.
    occurring_share: f64,
    splits_header_row: bool,
}

impl DelimiterFit {
    const RECORDS_INSPECTED: usize = 100;
    const CONVINCING_AGREEMENT: f64 = 0.8;
    const ON_MOST_LINES: f64 = 0.5;

    fn reader<'a>(
        text: &'a str,
        delimiter: u8,
        reading: &ReadingSettings,
    ) -> csv::Reader<&'a [u8]> {
        csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(delimiter)
            .quoting(reading.quotes_mark_fields)
            .from_reader(text.as_bytes())
    }

    /// The fit below the rows at the top the delimiter leaves whole, such as a title without
    /// delimiters, when the first row it splits reads like column names.
    fn measure_below_title(text: &str, delimiter: u8, reading: &ReadingSettings) -> Option<Self> {
        let header_index = reading.header_row.index();
        let (rows_left_whole, first_split) = Self::reader(text, delimiter, reading)
            .records()
            .skip(header_index)
            .take(HeaderRow::ROWS_SEARCHED)
            .map_while(std::result::Result::ok)
            .enumerate()
            .find(|(_, record)| record.len() > 1)?;
        let reads_like_names = first_split
            .iter()
            .all(|field| field.chars().any(char::is_alphabetic));
        if rows_left_whole == 0 || !reads_like_names {
            return None;
        }
        let header_row = RowNumber::at_index(header_index + rows_left_whole);
        Some(Self::measure(
            text,
            delimiter,
            &reading.clone().with_header_row(header_row),
        ))
    }

    fn measure(text: &str, delimiter: u8, reading: &ReadingSettings) -> Self {
        let mut reader = Self::reader(text, delimiter, reading);
        let header_index = reading.header_row.index();
        let mut records = 0;
        let mut split_records = 0;
        let mut splits_header_row = false;
        let mut field_counts: BTreeMap<usize, usize> = BTreeMap::new();
        let inspected = reader
            .records()
            .skip(header_index)
            .take(Self::RECORDS_INSPECTED);
        for (index, record) in inspected.enumerate() {
            let Ok(record) = record else { break };
            records += 1;
            if index == 0 {
                splits_header_row = record.len() > 1;
            }
            if record.len() > 1 {
                split_records += 1;
                *field_counts.entry(record.len()).or_default() += 1;
            }
        }
        let (field_count, agreeing) = field_counts
            .into_iter()
            .max_by_key(|&(count, records)| (records, count))
            .unwrap_or_default();
        let share = |part: usize| part as f64 / records.max(1) as f64;
        Self {
            delimiter,
            field_count,
            agreeing_share: share(agreeing),
            occurring_share: share(split_records),
            splits_header_row,
        }
    }

    /// Splits the header row and most rows below it.
    fn splits_the_table(&self) -> bool {
        self.splits_header_row && self.occurring_share > Self::ON_MOST_LINES
    }

    fn convinces(&self) -> bool {
        self.splits_the_table() && self.agreeing_share >= Self::CONVINCING_AGREEMENT
    }

    fn score(&self) -> f64 {
        self.agreeing_share + self.occurring_share
    }

    /// The better fit scores higher; between equal scores the one giving more fields, then the
    /// preferred delimiter.
    fn ranks_against(&self, other: &Self, preferred: u8) -> std::cmp::Ordering {
        self.score()
            .total_cmp(&other.score())
            .then(self.field_count.cmp(&other.field_count))
            .then((self.delimiter == preferred).cmp(&(other.delimiter == preferred)))
    }
}

pub struct CsvSource {
    file_name: String,
    /// Where the file was read from, when it was read from a file.
    path: Option<PathBuf>,
    not_text: Option<NotText>,
    text: String,
    reading: ReadingSettings,
    dialect: CsvDialect,
    delimiter_origin: DelimiterOrigin,
    fingerprint: ContentHash,
    header: HeaderRow,
    preparation: Preparation,
    empty_rows_left_out: usize,
    rows_with_extra_fields_left_out: ExampleRows,
}

/// The header row's names and where the columns read sit in the file. A column without a name
/// that is empty in every row is left out, unless the reading keeps it: spreadsheets leave such
/// columns behind when cells beyond the data were once touched. When the first row cannot be the
/// header, as with a title above the table, the row that looks like the header is proposed.
#[derive(Debug, Clone, Default)]
struct HeaderRow {
    row: RowNumber,
    names: Vec<String>,
    positions: Vec<usize>,
    width: usize,
}

impl HeaderRow {
    const ROWS_SEARCHED: usize = 20;
    const MOST_FILLED_SHARE_ABOVE: f64 = 0.5;

    fn read(source: &CsvSource) -> Result<Self> {
        let header_row = source.reading.header_row;
        let header = Self::at(source, header_row);
        let first_row_is_no_header = header_row.is_first()
            && matches!(
                header,
                Err(SplitterError::UnnamedColumns(_) | SplitterError::MissingHeader)
            );
        if !first_row_is_no_header {
            return header;
        }
        match Self::proposed_row(source)? {
            Some(proposed) => Err(SplitterError::HeaderFurtherDown(proposed)),
            None => header,
        }
    }

    /// The first row below the first that can be the header and holds clearly more values than
    /// every row above it; the condition keeps a header with gaps from losing to a fuller data row.
    fn proposed_row(source: &CsvSource) -> Result<Option<RowNumber>> {
        let mut most_filled_above = 0;
        for (index, record) in source.all_records().take(Self::ROWS_SEARCHED).enumerate() {
            let row = RowNumber::at_index(index);
            let filled = filled_fields(&record?);
            let fuller_than_above =
                crate::share(most_filled_above, filled) < Self::MOST_FILLED_SHARE_ABOVE;
            if !row.is_first() && fuller_than_above && Self::at(source, row).is_ok() {
                return Ok(Some(row));
            }
            most_filled_above = most_filled_above.max(filled);
        }
        Ok(None)
    }

    fn at(source: &CsvSource, row: RowNumber) -> Result<Self> {
        let record = source
            .all_records()
            .nth(row.index())
            .transpose()?
            .ok_or(SplitterError::MissingHeader)?;
        let names: Vec<String> = record
            .iter()
            .map(|header| header.trim().to_string())
            .collect();
        if names.iter().all(String::is_empty) {
            return Err(SplitterError::MissingHeader);
        }
        let unnamed: Vec<usize> = (0..names.len())
            .filter(|&position| names[position].is_empty())
            .collect();
        let unnamed_kept = if source.reading.leave_out_unnamed_empty_columns {
            source.positions_with_values(&unnamed, row)?
        } else {
            unnamed
        };
        if unnamed_kept.len() > 1 {
            let numbers = unnamed_kept.iter().map(|position| position + 1);
            return Err(SplitterError::UnnamedColumns(numbers.collect()));
        }
        let positions: Vec<usize> = (0..names.len())
            .filter(|position| !names[*position].is_empty() || unnamed_kept.contains(position))
            .collect();
        let mut seen = BTreeSet::new();
        for &position in &positions {
            if !seen.insert(&names[position]) {
                return Err(SplitterError::DuplicateHeader(names[position].clone()));
            }
        }
        Ok(Self {
            row,
            names: positions
                .iter()
                .map(|&position| names[position].clone())
                .collect(),
            positions,
            width: names.len(),
        })
    }

    fn fields(&self, record: &csv::StringRecord) -> Vec<String> {
        self.positions
            .iter()
            .map(|&position| record.get(position).unwrap_or_default().to_string())
            .collect()
    }

    fn left_out(&self) -> usize {
        self.width - self.positions.len()
    }
}

fn is_empty_row(record: &csv::StringRecord) -> bool {
    filled_fields(record) == 0
}

fn filled_fields(record: &csv::StringRecord) -> usize {
    record
        .iter()
        .filter(|field| !field.trim().is_empty())
        .count()
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColumnFill {
    pub name: String,
    pub filled_rows: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SourceProfile {
    pub rows: usize,
    pub columns: Vec<ColumnFill>,
    pub ragged: RaggedRows,
}

impl SourceProfile {
    pub fn filled_share(&self, column: &ColumnFill) -> f64 {
        crate::share(column.filled_rows, self.rows)
    }
}

impl CsvSource {
    pub fn open(path: &Path, preferred_delimiter: u8, reading: &ReadingSettings) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|error| SplitterError::io(path, error))?;
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut source = Self::from_bytes(file_name, bytes, preferred_delimiter, reading)?;
        source.set_path(path);
        Ok(source)
    }

    /// Takes the bytes over, so that a UTF-8 file is decoded in place and the raw bytes
    /// are not kept next to the text.
    pub fn from_bytes(
        file_name: impl Into<String>,
        bytes: impl Into<Vec<u8>>,
        preferred_delimiter: u8,
        reading: &ReadingSettings,
    ) -> Result<Self> {
        let mut source = Self::decoded(file_name, bytes, preferred_delimiter, reading);
        source.read_header()?;
        Ok(source)
    }

    /// The file decoded and its delimiter found, the header not read yet: enough to show the rows
    /// of a file whose header does not read.
    pub(crate) fn decoded(
        file_name: impl Into<String>,
        bytes: impl Into<Vec<u8>>,
        preferred_delimiter: u8,
        reading: &ReadingSettings,
    ) -> Self {
        let bytes = bytes.into();
        let encoding = reading
            .encoding
            .unwrap_or_else(|| TextEncoding::detect(&bytes));
        let fingerprint = ContentHash::of(&bytes);
        let not_text = NotText::of(&bytes, encoding);
        let text = encoding.decode(bytes);
        let (delimiter, delimiter_origin) = reading.delimiter.map_or_else(
            || CsvDialect::detect_delimiter(&text, preferred_delimiter, reading),
            |delimiter| (delimiter.byte(), DelimiterOrigin::Chosen),
        );
        Self {
            file_name: file_name.into(),
            path: None,
            not_text,
            text,
            reading: reading.clone(),
            dialect: CsvDialect {
                delimiter,
                encoding,
            },
            delimiter_origin,
            fingerprint,
            header: HeaderRow::default(),
            preparation: Preparation::default(),
            empty_rows_left_out: 0,
            rows_with_extra_fields_left_out: ExampleRows::default(),
        }
    }

    /// Reads the header and compiles the preparation for its columns; on failure the source
    /// stays without a header.
    pub(crate) fn read_header(&mut self) -> Result<()> {
        if let Some(not_text) = self.not_text {
            return Err(SplitterError::NotText(not_text));
        }
        let read = HeaderRow::read(self).and_then(|header| {
            let preparation = Preparation::for_columns(&self.reading.prepare, &header.names)?;
            Ok((header, preparation))
        });
        let (header, preparation) = read?;
        self.header = header;
        self.preparation = preparation;
        self.count_rows_left_out()
    }

    fn count_rows_left_out(&mut self) -> Result<()> {
        if !self.reading.leave_out_empty_rows && !self.reading.leave_out_rows_with_extra_fields {
            return Ok(());
        }
        let mut empty = 0;
        let mut with_extra_fields = ExampleRows::default();
        for record in self.rows_below_header() {
            let record = record?;
            if self.reading.leave_out_empty_rows && is_empty_row(&record) {
                empty += 1;
            } else if self.leaves_out_for_extra_fields(&record) {
                with_extra_fields.add(|| format!("line {}", self.line_of_record(&record)));
            }
        }
        self.empty_rows_left_out = empty;
        self.rows_with_extra_fields_left_out = with_extra_fields;
        Ok(())
    }

    /// Whether the reading leaves this row out for holding more fields than the header.
    fn leaves_out_for_extra_fields(&self, record: &csv::StringRecord) -> bool {
        self.reading.leave_out_rows_with_extra_fields && record.len() > self.header.width
    }

    /// Whether the reading leaves this row below the header out: empty, or with extra fields.
    pub(crate) fn leaves_out(&self, record: &csv::StringRecord) -> bool {
        (self.reading.leave_out_empty_rows && is_empty_row(record))
            || self.leaves_out_for_extra_fields(record)
    }

    fn line_of_record(&self, record: &csv::StringRecord) -> u64 {
        record.position().map_or(0, |start| self.line_of(start))
    }

    /// A warning when the text looks like it went through the wrong encoding.
    pub fn encoding_problem(&self) -> Option<Problem> {
        let read_once = self.dialect.encoding == TextEncoding::Utf8;
        (read_once && TextEncoding::looks_converted_twice(&self.text)).then(|| {
            Problem::new(
                ProblemKind::GarbledText,
                "the text looks converted twice (Ã¤ instead of ä)",
            )
        })
    }

    /// Which of the given positions hold a value in some row below the header row.
    fn positions_with_values(
        &self,
        positions: &[usize],
        header_row: RowNumber,
    ) -> Result<Vec<usize>> {
        let mut empty: Vec<usize> = positions.to_vec();
        for record in self.all_records().skip(header_row.index() + 1) {
            if empty.is_empty() {
                break;
            }
            let record = record?;
            empty.retain(|&position| record.get(position).unwrap_or_default().trim().is_empty());
        }
        Ok(positions
            .iter()
            .copied()
            .filter(|position| !empty.contains(position))
            .collect())
    }

    /// Every row of the file, the header row and any rows above it included.
    pub(crate) fn all_records(&self) -> impl Iterator<Item = csv::Result<csv::StringRecord>> + '_ {
        csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(self.dialect.delimiter)
            .quoting(self.reading.quotes_mark_fields)
            .from_reader(self.text.as_bytes())
            .into_records()
    }

    /// The line of the file a record starts on. After a CR LF line end the csv reader starts
    /// the next record at the line feed, before it has counted that line.
    fn line_of(&self, start: &csv::Position) -> u64 {
        let byte = usize::try_from(start.byte()).unwrap_or(usize::MAX);
        let starts_at_line_feed = self.text.as_bytes().get(byte) == Some(&b'\n');
        start.line() + u64::from(starts_at_line_feed)
    }

    /// The row of the file that starts at this byte of the text.
    pub(crate) fn record_at(&self, start: usize) -> Result<csv::StringRecord> {
        let rest = self.text.as_bytes().get(start..).unwrap_or_default();
        let record = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(self.dialect.delimiter)
            .quoting(self.reading.quotes_mark_fields)
            .from_reader(rest)
            .into_records()
            .next()
            .transpose()?;
        Ok(record.unwrap_or_default())
    }

    /// A row further down that looks like the header, while the first row is read as it: the
    /// row below a title that has no delimiters.
    pub(crate) fn proposed_header_row(&self) -> Result<Option<RowNumber>> {
        if !self.reading.header_row.is_first() {
            return Ok(None);
        }
        HeaderRow::proposed_row(self)
    }

    /// Where each column read sits among the fields of a row.
    pub(crate) fn column_positions(&self) -> &[usize] {
        &self.header.positions
    }

    /// The cell after the preparation rules for its column, given by its position among the
    /// columns read.
    pub fn prepare_cell(&self, column: usize, cell: String) -> String {
        self.preparation.prepare(column, cell, |_| {})
    }

    /// How many cells of each column the rule would change, added after the reading's rules.
    pub fn cells_changed_by(&self, rule: &PreparationRule) -> Result<BTreeMap<String, usize>> {
        let counted = self.cells_changed_while(rule, || true)?;
        Ok(counted.expect("a count that is always wanted finishes"))
    }

    /// How many cells per column the rule would change, counted only while the count is still
    /// wanted: a count a newer one replaced stops at the next row and gives nothing.
    pub fn cells_changed_while(
        &self,
        rule: &PreparationRule,
        still_wanted: impl Fn() -> bool,
    ) -> Result<Option<BTreeMap<String, usize>>> {
        let candidate = Preparation::for_columns(std::slice::from_ref(rule), self.headers())?;
        let mut counts = BTreeMap::new();
        for record in self.source_records() {
            if !still_wanted() {
                return Ok(None);
            }
            for (column, cell) in record?.fields.into_iter().enumerate() {
                let mut changed = false;
                candidate.prepare(column, cell, |_| changed = true);
                if changed {
                    *counts.entry(self.headers()[column].clone()).or_default() += 1;
                }
            }
        }
        Ok(Some(counts))
    }

    fn rows_below_header(&self) -> impl Iterator<Item = csv::Result<csv::StringRecord>> + '_ {
        self.all_records().skip(self.header.row.index() + 1)
    }

    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    pub fn file_stem(&self) -> String {
        Path::new(&self.file_name)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Whether writing to this path would replace the file read.
    pub fn is_read_from(&self, path: &Path) -> bool {
        let same_file = |read: &Path| match (read.canonicalize(), path.canonicalize()) {
            (Ok(read), Ok(written)) => read == written,
            _ => read == path,
        };
        self.path.as_deref().is_some_and(same_file)
    }

    pub(crate) fn set_path(&mut self, path: &Path) {
        self.path = Some(path.to_path_buf());
    }

    pub fn delimiter_origin(&self) -> DelimiterOrigin {
        self.delimiter_origin
    }

    /// Another candidate delimiter that splits the header row and most rows of a file read as
    /// one column: the delimiter the file probably uses. Below a title the delimiter leaves
    /// whole, a candidate counts only when the delimiter read with does not split the rows there
    /// too, as then the header row further down is what the file needs.
    pub fn probable_other_delimiter(&self) -> Option<u8> {
        if self.headers().len() > 1 {
            return None;
        }
        let splits_below_title = |delimiter: u8| {
            DelimiterFit::measure_below_title(&self.text, delimiter, &self.reading)
                .filter(DelimiterFit::splits_the_table)
        };
        let read_with_splits_below_title = splits_below_title(self.dialect.delimiter).is_some();
        CsvDialect::CANDIDATE_DELIMITERS
            .iter()
            .filter(|&&delimiter| delimiter != self.dialect.delimiter)
            .filter_map(|&delimiter| {
                let fit = DelimiterFit::measure(&self.text, delimiter, &self.reading);
                if fit.splits_the_table() {
                    Some(fit)
                } else if read_with_splits_below_title {
                    None
                } else {
                    splits_below_title(delimiter)
                }
            })
            .filter(DelimiterFit::splits_the_table)
            .max_by(|one, other| one.ranks_against(other, self.dialect.delimiter))
            .map(|fit| fit.delimiter)
    }

    pub fn dialect(&self) -> CsvDialect {
        self.dialect
    }

    /// The settings the file was read with, as given: what was left to detection stays unset.
    pub fn reading(&self) -> &ReadingSettings {
        &self.reading
    }

    pub fn fingerprint(&self) -> &ContentHash {
        &self.fingerprint
    }

    pub fn headers(&self) -> &[String] {
        &self.header.names
    }

    /// How many rows above the header row, such as a title, were left out.
    pub fn rows_above_header(&self) -> usize {
        self.header.row.index()
    }

    /// How many rows below the header without a single value were left out.
    pub fn empty_rows_left_out(&self) -> usize {
        self.empty_rows_left_out
    }

    /// The rows left out for holding more fields than the header, with the first of their lines.
    pub fn rows_with_extra_fields_left_out(&self) -> &ExampleRows {
        &self.rows_with_extra_fields_left_out
    }

    /// How many columns without a name and without values were left out.
    pub fn left_out_columns(&self) -> usize {
        self.header.left_out()
    }

    pub fn column_index(&self, column: &str) -> Result<usize> {
        self.header
            .names
            .iter()
            .position(|header| header == column)
            .ok_or_else(|| SplitterError::MissingColumn(column.to_string()))
    }

    /// The data records cut or padded to the header's width; see `source_records` for what
    /// was cut.
    pub fn records(&self) -> impl Iterator<Item = Result<Vec<String>>> + '_ {
        self.source_records()
            .map(|record| record.map(|record| record.fields))
    }

    /// The data records as read and prepared: what every layer, the output included, works on.
    pub fn source_records(&self) -> impl Iterator<Item = Result<SourceRecord>> + '_ {
        self.records_as_read().map(|record| {
            let record = record?;
            Ok(SourceRecord {
                fields: self.preparation.prepared(record.fields),
                ..record
            })
        })
    }

    /// The data records before the preparation rules changed their cells.
    pub fn records_as_read(&self) -> impl Iterator<Item = Result<SourceRecord>> + '_ {
        let data_rows = self
            .rows_below_header()
            .filter(move |record| !record.as_ref().is_ok_and(|record| self.leaves_out(record)));
        data_rows.map(move |record| {
            let record = record?;
            Ok(SourceRecord {
                line: self.line_of_record(&record),
                width: RecordWidth::of(record.len(), self.header.width),
                fields: self.header.fields(&record),
            })
        })
    }

    /// Which cells each preparation rule changes.
    pub fn changes(&self) -> Result<ChangeIndex> {
        let mut changes = ChangeIndex::new(self.reading.prepare.len(), self.headers());
        for (row, record) in self.records_as_read().enumerate() {
            for (column, cell) in record?.fields.into_iter().enumerate() {
                let cell_position = CellPosition { row, column };
                self.preparation
                    .prepare(column, cell, |rule| changes.note(rule, cell_position));
            }
        }
        Ok(changes)
    }

    /// Whether the output differs from the file even where no column is split: rows or columns
    /// are left out, the text is not UTF-8, or rules prepare the cells.
    pub fn changes_content(&self) -> bool {
        self.rows_above_header() > 0
            || self.empty_rows_left_out > 0
            || self.rows_with_extra_fields_left_out.rows > 0
            || self.left_out_columns() > 0
            || self.dialect.encoding != TextEncoding::Utf8
            || !self.reading.prepare.is_empty()
    }

    pub fn column_values(&self, column: &str) -> Result<Vec<String>> {
        let index = self.column_index(column)?;
        self.records()
            .map(|record| record.map(|mut fields| std::mem::take(&mut fields[index])))
            .collect()
    }

    pub fn column_profile(&self, column: &str) -> Result<ColumnProfile> {
        let values = self.column_values(column)?;
        Ok(ColumnProfile::of(
            column,
            values,
            char::from(self.dialect.delimiter),
        ))
    }

    pub fn sample(&self, column: &str, max_size: usize) -> Result<ColumnSample> {
        Ok(ColumnSample::evenly_spaced(
            column,
            self.column_values(column)?,
            max_size,
        ))
    }

    pub fn profile(&self) -> Result<SourceProfile> {
        let mut filled_rows = vec![0; self.header.names.len()];
        let mut rows = 0;
        let mut ragged = RaggedRows::default();
        for record in self.source_records() {
            let record = record?;
            rows += 1;
            ragged.note(&record, None);
            for (index, field) in record.fields.iter().enumerate() {
                if !field.trim().is_empty() {
                    filled_rows[index] += 1;
                }
            }
        }
        let columns = self
            .header
            .names
            .iter()
            .zip(filled_rows)
            .map(|(name, filled_rows)| ColumnFill {
                name: name.clone(),
                filled_rows,
            })
            .collect();
        Ok(SourceProfile {
            rows,
            columns,
            ragged,
        })
    }
}

/// A data record with its line in the file and how its field count compared with the header's.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceRecord {
    pub fields: Vec<String>,
    pub line: u64,
    pub width: RecordWidth,
}

impl SourceRecord {
    /// The key column's value, or the line in the file when there is no key column.
    pub fn label(&self, key_index: Option<usize>) -> String {
        match key_index {
            Some(index) => self.fields[index].clone(),
            None => format!("{} {}", RaggedRows::LINE_LABEL, self.line),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordWidth {
    AsHeader,
    ExtraFields,
    MissingFields,
}

impl RecordWidth {
    fn of(fields: usize, header_fields: usize) -> Self {
        match fields.cmp(&header_fields) {
            std::cmp::Ordering::Equal => Self::AsHeader,
            std::cmp::Ordering::Greater => Self::ExtraFields,
            std::cmp::Ordering::Less => Self::MissingFields,
        }
    }
}

/// The records whose field count differs from the header's. Extra fields are not written to
/// the output, so they are a warning; missing fields read as empty, as many programs leave out
/// trailing empty fields.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RaggedRows {
    pub extra_fields: ExampleRows,
    pub missing_fields: ExampleRows,
}

impl RaggedRows {
    pub const LINE_LABEL: &'static str = "line";

    pub fn note(&mut self, record: &SourceRecord, key_index: Option<usize>) {
        let rows = match record.width {
            RecordWidth::AsHeader => return,
            RecordWidth::ExtraFields => &mut self.extra_fields,
            RecordWidth::MissingFields => &mut self.missing_fields,
        };
        rows.add(|| record.label(key_index));
    }

    pub fn has_extra_fields(&self) -> bool {
        self.extra_fields.rows > 0
    }

    pub fn is_empty(&self) -> bool {
        self.extra_fields.rows == 0 && self.missing_fields.rows == 0
    }
}

/// How many rows have something, with the first few of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ExampleRows {
    pub rows: usize,
    pub examples: Vec<String>,
}

impl ExampleRows {
    pub const MAX_EXAMPLES: usize = 5;

    pub(crate) fn add(&mut self, label: impl FnOnce() -> String) {
        self.rows += 1;
        if self.examples.len() < Self::MAX_EXAMPLES {
            self.examples.push(label());
        }
    }
}

/// The values a review works on: evenly spaced over the column, then the rows a column check
/// pointed at that the spacing missed. Those extra rows are shown, but statistics leave them out,
/// so that they do not lift a step's coverage, the baseline for later drift warnings.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnSample {
    column: String,
    cells: Vec<String>,
    extra_rows: usize,
    whole_column: Arc<[String]>,
}

impl ColumnSample {
    pub fn evenly_spaced(column: &str, values: Vec<String>, max_size: usize) -> Self {
        Self::evenly_spaced_including(column, values, max_size, &[])
    }

    /// An evenly spaced sample that also contains the filled values of the wanted rows, each
    /// once; those the spacing did not choose come last, as extra rows.
    pub fn evenly_spaced_including(
        column: &str,
        values: Vec<String>,
        max_size: usize,
        wanted_rows: &[usize],
    ) -> Self {
        let is_filled = |row: &usize| {
            values
                .get(*row)
                .is_some_and(|value| !value.trim().is_empty())
        };
        let wanted: BTreeSet<usize> = wanted_rows.iter().copied().filter(is_filled).collect();
        let filled: Vec<usize> = (0..values.len()).filter(is_filled).collect();
        let spaced_size = max_size.saturating_sub(wanted.len());
        let spaced: Vec<usize> = if filled.len() <= spaced_size {
            filled
        } else {
            (0..spaced_size)
                .map(|position| filled[position * filled.len() / spaced_size])
                .collect()
        };
        let chosen: BTreeSet<usize> = spaced.iter().copied().collect();
        let extra: Vec<usize> = wanted
            .into_iter()
            .filter(|row| !chosen.contains(row))
            .collect();
        Self {
            column: column.to_string(),
            extra_rows: extra.len(),
            cells: spaced
                .into_iter()
                .chain(extra)
                .map(|row| values[row].clone())
                .collect(),
            whole_column: values.into(),
        }
    }

    /// The sample as the steps of a recipe with these input settings see it.
    pub fn read_with(&self, input: &InputSettings) -> Self {
        Self {
            column: self.column.clone(),
            cells: self
                .cells
                .iter()
                .map(|cell| input.read_cell(cell).into_owned())
                .collect(),
            extra_rows: self.extra_rows,
            whole_column: Arc::clone(&self.whole_column),
        }
    }

    /// Every value of the column as read from the file, the sample's and all others.
    pub fn whole_column(&self) -> &Arc<[String]> {
        &self.whole_column
    }

    pub fn column(&self) -> &str {
        &self.column
    }

    pub fn cells(&self) -> &[String] {
        &self.cells
    }

    /// The rows statistics count: all but the extra rows at the end.
    pub fn counted_rows(&self) -> usize {
        self.cells.len() - self.extra_rows
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}
