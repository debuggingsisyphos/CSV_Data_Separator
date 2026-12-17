use crate::csv_source::TextEncoding;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// How a file is read: encoding and delimiter are detected unless set, the header is in the
/// first row unless another is named, and empty rows and empty columns without a name are left
/// out unless that is turned off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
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

    pub fn with_header_row(self, header_row: RowNumber) -> Self {
        Self { header_row, ..self }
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
