use crate::csv_source::{CsvSource, TextEncoding};
use crate::error;
use crate::identity::{ContentHash, ContentHasher};
use crate::normalize::NormalizeOp;
use crate::preparation::{ColumnScope, PreparationRule};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// How a file is read: encoding and delimiter are detected unless set, the header is in the
/// first row unless another is named, and empty rows and empty columns without a name are left
/// out unless that is turned off. The preparation rules then change the cells, in their order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadingSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<TextEncoding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delimiter: Option<Delimiter>,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub quotes_mark_fields: bool,
    #[serde(default, skip_serializing_if = "RowNumber::is_first")]
    pub header_row: RowNumber,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub leave_out_empty_rows: bool,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub leave_out_unnamed_empty_columns: bool,
    /// Rows with more fields than the header are left out, counted and listed, instead of read
    /// with their extra fields cut off.
    #[serde(default, skip_serializing_if = "is_no")]
    pub leave_out_rows_with_extra_fields: bool,
    /// A column that names the rows in reports, such as an article number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_column: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prepare: Vec<PreparationRule>,
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

fn is_no(value: &bool) -> bool {
    !*value
}

impl Default for ReadingSettings {
    fn default() -> Self {
        Self {
            encoding: None,
            delimiter: None,
            quotes_mark_fields: true,
            header_row: RowNumber::FIRST,
            leave_out_empty_rows: true,
            leave_out_unnamed_empty_columns: true,
            leave_out_rows_with_extra_fields: false,
            key_column: None,
            prepare: Vec::new(),
        }
    }
}

impl ReadingSettings {
    pub fn with_encoding(self, encoding: TextEncoding) -> Self {
        Self {
            encoding: Some(encoding),
            ..self
        }
    }

    pub fn with_delimiter(self, delimiter: Delimiter) -> Self {
        Self {
            delimiter: Some(delimiter),
            ..self
        }
    }

    pub fn with_header_row(self, header_row: RowNumber) -> Self {
        Self { header_row, ..self }
    }

    /// The settings with the rule added after the others.
    pub fn with_rule(mut self, rule: PreparationRule) -> Self {
        self.prepare.push(rule);
        self
    }

    /// The settings without this rule, wherever it stands among the others.
    pub fn without_rule(mut self, rule: &PreparationRule) -> Self {
        self.prepare.retain(|kept| kept != rule);
        self
    }

    /// The rules made for this column alone.
    pub fn rules_only_for<'a>(
        &'a self,
        column: &'a str,
    ) -> impl Iterator<Item = &'a PreparationRule> {
        self.prepare.iter().filter(move |rule| {
            matches!(&rule.scope, ColumnScope::Columns(names) if names.as_slice() == [column])
        })
    }

    /// The operations of the rules that change this column, in their order.
    pub fn ops_for<'a>(&'a self, column: &'a str) -> impl Iterator<Item = &'a NormalizeOp> {
        self.prepare
            .iter()
            .filter(move |rule| rule.scope.applies_to(column))
            .map(|rule| &rule.op)
    }

    /// The settings without their preparation rules.
    pub fn without_rules(&self) -> Self {
        Self {
            prepare: Vec::new(),
            ..self.clone()
        }
    }
}

/// A hash of each column's values as read and prepared: a column whose hash a new reading
/// changes has other values, so what was decided about it needs a second look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColumnFingerprints(BTreeMap<String, ContentHash>);

impl ColumnFingerprints {
    pub fn of(source: &CsvSource) -> error::Result<Self> {
        let mut hashers = vec![ContentHasher::default(); source.headers().len()];
        for record in source.source_records() {
            for (hasher, cell) in hashers.iter_mut().zip(&record?.fields) {
                hasher.add(cell);
            }
        }
        let hashes = source
            .headers()
            .iter()
            .cloned()
            .zip(hashers.into_iter().map(ContentHasher::finish))
            .collect();
        Ok(Self(hashes))
    }
}

/// The columns whose values a new reading changes or that it no longer reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadingChange {
    pub changed: Vec<String>,
    pub gone: Vec<String>,
}

impl ReadingChange {
    pub fn between(before: &ColumnFingerprints, after: &ColumnFingerprints) -> Self {
        let mut change = Self::default();
        for (column, hash) in &before.0 {
            match after.0.get(column) {
                Some(new_hash) if new_hash == hash => {}
                Some(_) => change.changed.push(column.clone()),
                None => change.gone.push(column.clone()),
            }
        }
        change
    }

    /// When the earlier reading cannot be read any more, every column counts as changed.
    pub fn of_all(columns: impl IntoIterator<Item = String>) -> Self {
        Self {
            changed: columns.into_iter().collect(),
            gone: Vec::new(),
        }
    }

    /// The change limited to these columns.
    pub fn among(self, columns: &[String]) -> Self {
        let kept = |names: Vec<String>| {
            names
                .into_iter()
                .filter(|name| columns.contains(name))
                .collect()
        };
        Self {
            changed: kept(self.changed),
            gone: kept(self.gone),
        }
    }

    pub fn touched(&self) -> impl Iterator<Item = &String> {
        self.changed.iter().chain(&self.gone)
    }

    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.gone.is_empty()
    }
}

/// A row of the file as a person counts it: the first row is 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "usize", into = "usize")]
pub struct RowNumber(usize);

impl RowNumber {
    pub const FIRST: Self = Self(1);

    /// The row at this position, counted from 0 as iterators count.
    pub fn at_index(index: usize) -> Self {
        Self(index + Self::FIRST.0)
    }

    pub fn index(self) -> usize {
        self.0 - Self::FIRST.0
    }

    pub fn is_first(&self) -> bool {
        *self == Self::FIRST
    }

    /// The row just before this one, the last of the rows above it.
    pub fn previous(self) -> Option<Self> {
        (!self.is_first()).then(|| Self(self.0 - 1))
    }
}

impl Default for RowNumber {
    fn default() -> Self {
        Self::FIRST
    }
}

impl TryFrom<usize> for RowNumber {
    type Error = String;

    fn try_from(number: usize) -> Result<Self, Self::Error> {
        if number < Self::FIRST.0 {
            return Err(format!("rows are counted from {}", Self::FIRST.0));
        }
        Ok(Self(number))
    }
}

impl From<RowNumber> for usize {
    fn from(row: RowNumber) -> Self {
        row.0
    }
}

impl FromStr for RowNumber {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let number: usize = text
            .parse()
            .map_err(|_| format!("'{text}' is not a row number"))?;
        Self::try_from(number)
    }
}

impl fmt::Display for RowNumber {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// The character between the fields of a row: a single ASCII character other than a quote or a
/// line break, written as itself or, for the tab, as `\t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Delimiter(u8);

impl Delimiter {
    const TAB: u8 = b'\t';
    const TAB_NAMES: [&'static str; 2] = ["\\t", "tab"];
    const NOT_ALLOWED: [u8; 3] = *b"\"\n\r";

    pub fn byte(self) -> u8 {
        self.0
    }

    fn unusable(shown: impl fmt::Display) -> String {
        format!("'{shown}' cannot separate fields: use a single character such as ; , | or \\t")
    }
}

impl TryFrom<u8> for Delimiter {
    type Error = String;

    fn try_from(byte: u8) -> Result<Self, Self::Error> {
        if !byte.is_ascii() || Self::NOT_ALLOWED.contains(&byte) {
            return Err(Self::unusable(char::from(byte).escape_default()));
        }
        Ok(Self(byte))
    }
}

impl FromStr for Delimiter {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if Self::TAB_NAMES.contains(&text) {
            return Ok(Self(Self::TAB));
        }
        match text.as_bytes() {
            [byte] => Self::try_from(*byte),
            _ => Err(Self::unusable(text)),
        }
    }
}

impl TryFrom<String> for Delimiter {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<Delimiter> for String {
    fn from(delimiter: Delimiter) -> Self {
        delimiter.to_string()
    }
}

impl fmt::Display for Delimiter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Self::TAB => formatter.write_str(Self::TAB_NAMES[0]),
            other => write!(formatter, "{}", char::from(other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_write_nothing() {
        let text = toml_edit::ser::to_string(&ReadingSettings::default()).unwrap();
        assert_eq!(text.trim(), "");
    }

    #[test]
    fn set_values_are_written_and_read_back() {
        let settings = ReadingSettings {
            delimiter: Some("\\t".parse().unwrap()),
            quotes_mark_fields: false,
            ..ReadingSettings::default()
        }
        .with_encoding(TextEncoding::Windows1252)
        .with_header_row(RowNumber::at_index(3));
        let text = toml_edit::ser::to_string(&settings).unwrap();
        assert!(text.contains("header_row = 4"), "{text}");
        assert!(text.contains(r"delimiter = '\t'"), "{text}");
        let read: ReadingSettings = toml_edit::de::from_str(&text).unwrap();
        assert_eq!(read, settings);
    }

    #[test]
    fn row_zero_and_unusable_delimiters_are_rejected() {
        assert!(toml_edit::de::from_str::<ReadingSettings>("header_row = 0").is_err());
        assert!("ab".parse::<Delimiter>().is_err());
        assert!("\"".parse::<Delimiter>().is_err());
        assert!("ä".parse::<Delimiter>().is_err());
        assert_eq!("tab".parse::<Delimiter>().unwrap().byte(), b'\t');
    }

    #[test]
    fn rows_count_from_one() {
        let fourth = RowNumber::at_index(3);
        assert_eq!(fourth.to_string(), "4");
        assert_eq!(fourth.index(), 3);
        assert_eq!(fourth.previous(), Some(RowNumber::at_index(2)));
        assert_eq!(RowNumber::FIRST.previous(), None);
    }
}
