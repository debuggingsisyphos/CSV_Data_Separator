use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use crate::preparation::{CellPosition, ChangeIndex, Preparation, PreparationRule};
use crate::problem::{Problem, ProblemKind};
use crate::profile::ColumnProfile;
use crate::reading::{ReadingSettings, RowNumber};
use crate::recipe::InputSettings;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::str::FromStr;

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
                let (original, _, _) = encoding_rs::WINDOWS_1252.encode(&once);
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

    /// True when UTF-8 text was converted a second time: written back as windows-1252, every
    /// special character turns into valid UTF-8 again.
    pub fn looks_converted_twice(text: &str) -> bool {
        if text.is_ascii() {
            return false;
        }
        let (bytes, _, unmappable) = encoding_rs::WINDOWS_1252.encode(text);
        !unmappable && std::str::from_utf8(&bytes).is_ok()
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvDialect {
    pub delimiter: u8,
    pub encoding: TextEncoding,
}

impl CsvDialect {
    pub const CANDIDATE_DELIMITERS: [u8; 4] = *b";,\t|";
    const RECORDS_INSPECTED: usize = 100;

    pub fn detect_delimiter(text: &str, preferred: u8, quotes_mark_fields: bool) -> u8 {
        let consistent_field_counts: Vec<(u8, usize)> = Self::CANDIDATE_DELIMITERS
            .iter()
            .filter_map(|&delimiter| {
                Self::consistent_field_count(text, delimiter, quotes_mark_fields)
                    .map(|count| (delimiter, count))
            })
            .collect();
        let widest = consistent_field_counts
            .iter()
            .map(|&(_, count)| count)
            .max();
        let widest_delimiters: Vec<u8> = consistent_field_counts
            .iter()
            .filter(|&&(_, count)| Some(count) == widest)
            .map(|&(delimiter, _)| delimiter)
            .collect();
        if widest_delimiters.contains(&preferred) || widest_delimiters.is_empty() {
            preferred
        } else {
            widest_delimiters[0]
        }
    }

    fn consistent_field_count(
        text: &str,
        delimiter: u8,
        quotes_mark_fields: bool,
    ) -> Option<usize> {
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(delimiter)
            .quoting(quotes_mark_fields)
            .from_reader(text.as_bytes());
        let mut field_counts = reader
            .records()
            .take(Self::RECORDS_INSPECTED)
            .map(|record| record.map(|fields| fields.len()));
        let first = field_counts.next()?.ok()?;
        let all_equal = field_counts.all(|count| count.ok() == Some(first));
        (all_equal && first > 1).then_some(first)
    }

    pub fn delimiter_label(&self) -> String {
        match self.delimiter {
            b'\t' => "\\t".to_string(),
            other => (other as char).to_string(),
        }
    }
}

pub struct CsvSource {
    file_name: String,
    text: String,
    reading: ReadingSettings,
    dialect: CsvDialect,
    fingerprint: ContentHash,
    header: HeaderRow,
    preparation: Preparation,
    empty_rows_left_out: usize,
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
        Self::from_bytes(file_name, bytes, preferred_delimiter, reading)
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
        let text = encoding.decode(bytes);
        let delimiter = reading.delimiter.map_or_else(
            || CsvDialect::detect_delimiter(&text, preferred_delimiter, reading.quotes_mark_fields),
            |delimiter| delimiter.byte(),
        );
        Self {
            file_name: file_name.into(),
            text,
            reading: reading.clone(),
            dialect: CsvDialect {
                delimiter,
                encoding,
            },
            fingerprint,
            header: HeaderRow::default(),
            preparation: Preparation::default(),
            empty_rows_left_out: 0,
        }
    }

    /// Reads the header and compiles the preparation for its columns; on failure the source
    /// stays without a header.
    pub(crate) fn read_header(&mut self) -> Result<()> {
        let read = HeaderRow::read(self).and_then(|header| {
            let preparation = Preparation::for_columns(&self.reading.prepare, &header.names)?;
            Ok((header, preparation))
        });
        let (header, preparation) = read?;
        self.header = header;
        self.preparation = preparation;
        if self.reading.leave_out_empty_rows {
            self.empty_rows_left_out = self.count_empty_rows()?;
        }
        Ok(())
    }

    fn count_empty_rows(&self) -> Result<usize> {
        let mut empty = 0;
        for record in self.rows_below_header() {
            if is_empty_row(&record?) {
                empty += 1;
            }
        }
        Ok(empty)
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
        let candidate = Preparation::for_columns(std::slice::from_ref(rule), self.headers())?;
        let mut counts = BTreeMap::new();
        for record in self.source_records() {
            for (column, cell) in record?.fields.into_iter().enumerate() {
                let mut changed = false;
                candidate.prepare(column, cell, |_| changed = true);
                if changed {
                    *counts.entry(self.headers()[column].clone()).or_default() += 1;
                }
            }
        }
        Ok(counts)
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
        let leave_out_empty = self.reading.leave_out_empty_rows;
        let data_rows = self
            .rows_below_header()
            .filter(move |record| !(leave_out_empty && record.as_ref().is_ok_and(is_empty_row)));
        data_rows.map(move |record| {
            let record = record?;
            Ok(SourceRecord {
                line: record.position().map_or(0, |start| self.line_of(start)),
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
        }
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
