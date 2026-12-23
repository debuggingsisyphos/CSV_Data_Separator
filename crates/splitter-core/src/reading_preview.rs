use crate::csv_source::{CsvDialect, CsvSource, DelimiterOrigin};
use crate::error::{Result, SplitterError};
use crate::problem::Problem;
use crate::reading::ReadingSettings;
use crate::row_order::{RowOrder, SortDirection};
use rayon::prelude::*;
use std::path::Path;

/// What a row of the file is to the reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowRole {
    AboveHeader,
    Header,
    /// A row the reading leaves out: empty, or with more fields than the header.
    LeftOut,
    /// A data row, counted from 0 below the header as the layers count it.
    Data(usize),
    /// A row of a file whose header does not read.
    Unread,
}

/// The file as layer 1 shows it: every row as read, found by where it starts so that only the
/// rows on screen are parsed, with what each row is to the reading. A file whose header does not
/// read is shown all the same, with the problem.
pub struct ReadingPreview {
    source: CsvSource,
    problem: Option<Problem>,
    starts: Vec<usize>,
    roles: Vec<RowRole>,
    data_rows: Vec<usize>,
    widest_row: usize,
}

impl ReadingPreview {
    /// Fails only when the file cannot be read at all.
    pub fn read(path: &Path, preferred_delimiter: u8, reading: &ReadingSettings) -> Result<Self> {
        let bytes = std::fs::read(path).map_err(|error| SplitterError::io(path, error))?;
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut preview = Self::from_bytes(file_name, bytes, preferred_delimiter, reading)?;
        preview.source.set_path(path);
        Ok(preview)
    }

    pub fn from_bytes(
        file_name: impl Into<String>,
        bytes: impl Into<Vec<u8>>,
        preferred_delimiter: u8,
        reading: &ReadingSettings,
    ) -> Result<Self> {
        let mut source = CsvSource::decoded(file_name, bytes, preferred_delimiter, reading);
        let problem = source.read_header().err().map(|error| error.problem());
        let mut preview = Self {
            source,
            problem,
            starts: Vec::new(),
            roles: Vec::new(),
            data_rows: Vec::new(),
            widest_row: 0,
        };
        preview.index_rows()?;
        Ok(preview)
    }

    fn index_rows(&mut self) -> Result<()> {
        let readable = self.problem.is_none();
        let header_index = self.source.rows_above_header();
        for (index, record) in self.source.all_records().enumerate() {
            let record = record?;
            let start = record.position().map_or(0, csv::Position::byte);
            self.starts
                .push(usize::try_from(start).expect("a text in memory fits its positions"));
            self.widest_row = self.widest_row.max(record.len());
            let left_out = self.source.leaves_out(&record);
            let role = match index.cmp(&header_index) {
                _ if !readable => RowRole::Unread,
                std::cmp::Ordering::Less => RowRole::AboveHeader,
                std::cmp::Ordering::Equal => RowRole::Header,
                std::cmp::Ordering::Greater if left_out => RowRole::LeftOut,
                std::cmp::Ordering::Greater => {
                    self.data_rows.push(index);
                    RowRole::Data(self.data_rows.len() - 1)
                }
            };
            self.roles.push(role);
        }
        Ok(())
    }

    /// The source read from the file, when its header reads.
    pub fn source(&self) -> Option<&CsvSource> {
        self.problem.is_none().then_some(&self.source)
    }

    /// Why the file does not read with these settings.
    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_ref()
    }

    pub fn dialect(&self) -> CsvDialect {
        self.source.dialect()
    }

    pub fn delimiter_origin(&self) -> DelimiterOrigin {
        self.source.delimiter_origin()
    }

    pub fn reading(&self) -> &ReadingSettings {
        self.source.reading()
    }

    pub fn file_name(&self) -> &str {
        self.source.file_name()
    }

    /// The column names, empty while the header does not read.
    pub fn headers(&self) -> &[String] {
        self.source.headers()
    }

    pub fn rows(&self) -> usize {
        self.starts.len()
    }

    /// The most fields any row has: the width of the preview.
    pub fn widest_row(&self) -> usize {
        self.widest_row
    }

    pub fn role(&self, row: usize) -> RowRole {
        self.roles[row]
    }

    /// The row of the file a data row is in.
    pub fn row_of_data_row(&self, data_row: usize) -> usize {
        self.data_rows[data_row]
    }

    /// The column read at this field of a row, by its position among the columns read.
    pub fn column_at(&self, field: usize) -> Option<usize> {
        self.source
            .column_positions()
            .iter()
            .position(|&position| position == field)
    }

    /// Where a column read sits among the fields of a row.
    pub fn field_of(&self, column: usize) -> usize {
        self.source.column_positions()[column]
    }

    /// Every row of the file with its data rows sorted by a column as prepared. The header and
    /// the rows above it stay on top, rows the reading leaves out go to the end. `None` when
    /// the order is no longer wanted.
    pub fn sorted_by(
        &self,
        column: usize,
        direction: SortDirection,
        still_wanted: impl Fn() -> bool + Sync,
    ) -> Result<Option<RowOrder>> {
        let field = self.field_of(column);
        let mut above = Vec::new();
        let mut left_out = Vec::new();
        let mut as_read = Vec::with_capacity(self.data_rows.len());
        for (row, record) in self.source.all_records().enumerate() {
            match self.roles[row] {
                RowRole::AboveHeader | RowRole::Header => above.push(row),
                RowRole::LeftOut | RowRole::Unread => left_out.push(row),
                RowRole::Data(_) => {
                    let cell = record?.get(field).unwrap_or_default().to_string();
                    as_read.push((row, cell));
                }
            }
        }
        let prepared: Option<Vec<(usize, String)>> = as_read
            .into_par_iter()
            .map(|(row, cell)| {
                still_wanted().then(|| (row, self.source.prepare_cell(column, cell)))
            })
            .collect();
        Ok(prepared.map(|values| RowOrder::sorted(values, direction).between(above, left_out)))
    }

    /// The fields of a row as read and, in data rows, as prepared.
    pub fn row(&self, row: usize) -> Result<Vec<PreviewCell>> {
        let record = self.source.record_at(self.starts[row])?;
        let is_data = matches!(self.roles[row], RowRole::Data(_));
        let cells = record
            .iter()
            .enumerate()
            .map(|(field, as_read)| {
                let column = self.column_at(field);
                let prepared = match column {
                    Some(column) if is_data => {
                        self.source.prepare_cell(column, as_read.to_string())
                    }
                    _ => as_read.to_string(),
                };
                PreviewCell {
                    as_read: as_read.to_string(),
                    prepared,
                    column,
                }
            })
            .collect();
        Ok(cells)
    }
}

/// A field of a row in the preview: as read, as prepared, and the column it belongs to; `None`
/// for a field outside the columns read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewCell {
    pub as_read: String,
    pub prepared: String,
    pub column: Option<usize>,
}

impl PreviewCell {
    pub fn is_changed(&self) -> bool {
        self.as_read != self.prepared
    }
}
