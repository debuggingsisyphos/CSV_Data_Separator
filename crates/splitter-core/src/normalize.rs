use crate::csv_source::CsvSource;
use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use crate::reading::ReadingSettings;
use crate::rule::compile_regex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const MAP_FILE_DELIMITER: u8 = b';';
const MAP_FROM_COLUMN: usize = 0;
const MAP_TO_COLUMN: usize = 1;

/// One change to a value. In a recipe it changes a new column's value; as a preparation rule of
/// the reading it changes the cell before anything else sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum NormalizeOp {
    Trim,
    Lowercase,
    Uppercase,
    Replace {
        from: String,
        to: String,
        /// Replaces only a value that is `from` as a whole, such as a placeholder.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        whole_cell: bool,
    },
    RegexReplace {
        pattern: String,
        with: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        whole_cell: bool,
    },
    Map(MapLookup),
    NonBreakingSpaces,
    InvisibleCharacters,
    ControlCharacters,
    /// Runs of white space, line breaks included, become one space and the ends are trimmed.
    CollapseSpaces,
}

impl NormalizeOp {
    /// The operations that repair how text is written and need nothing filled in.
    pub const READY_MADE: [Self; 5] = [
        Self::Trim,
        Self::CollapseSpaces,
        Self::NonBreakingSpaces,
        Self::InvisibleCharacters,
        Self::ControlCharacters,
    ];

    /// The ready-made operation with this name, written as in checklists or with `-` for `_`,
    /// as on the command line.
    pub fn ready_made(name: &str) -> std::result::Result<Self, String> {
        let wanted = name.replace('-', "_");
        Self::READY_MADE
            .into_iter()
            .find(|op| op.name() == wanted)
            .ok_or_else(|| {
                let names: Vec<String> = Self::READY_MADE.iter().map(Self::flag_name).collect();
                format!("'{name}' is no ready-made rule (use {})", names.join(", "))
            })
    }

    /// The name as written on the command line, such as `non-breaking-spaces`.
    pub fn flag_name(&self) -> String {
        self.name().replace('_', "-")
    }

    /// Whether the operation has values of its own, such as the text it replaces.
    pub fn has_settings(&self) -> bool {
        matches!(
            self,
            Self::Replace { .. } | Self::RegexReplace { .. } | Self::Map(_)
        )
    }

    /// The name the operation has in recipes and checklists.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Trim => "trim",
            Self::Lowercase => "lowercase",
            Self::Uppercase => "uppercase",
            Self::Replace { .. } => "replace",
            Self::RegexReplace { .. } => "regex_replace",
            Self::Map(_) => "map",
            Self::NonBreakingSpaces => "non_breaking_spaces",
            Self::InvisibleCharacters => "invisible_characters",
            Self::ControlCharacters => "control_characters",
            Self::CollapseSpaces => "collapse_spaces",
        }
    }
}

impl std::fmt::Display for NormalizeOp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let whole_cells = |whole_cell: &bool| {
            if *whole_cell {
                ", whole cells only"
            } else {
                ""
            }
        };
        match self {
            Self::Replace {
                from,
                to,
                whole_cell,
            } if to.is_empty() => write!(formatter, "remove {from:?}{}", whole_cells(whole_cell)),
            Self::Replace {
                from,
                to,
                whole_cell,
            } => write!(
                formatter,
                "replace {from:?} with {to:?}{}",
                whole_cells(whole_cell)
            ),
            Self::RegexReplace {
                pattern,
                with,
                whole_cell,
            } => write!(
                formatter,
                "replace the pattern {pattern:?} with {with:?}{}",
                whole_cells(whole_cell)
            ),
            Self::Map(_) => formatter.write_str("map values"),
            Self::NonBreakingSpaces => formatter.write_str("non-breaking spaces become spaces"),
            Self::InvisibleCharacters => formatter.write_str("remove invisible characters"),
            Self::ControlCharacters => formatter.write_str("remove control characters"),
            Self::CollapseSpaces => formatter.write_str("collapse runs of spaces and trim"),
            Self::Trim | Self::Lowercase | Self::Uppercase => formatter.write_str(self.name()),
        }
    }
}

/// Characters that are hard to see in a cell, each repaired by a ready-made operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HiddenCharacter {
    NonBreakingSpace,
    Invisible,
    Control,
}

impl HiddenCharacter {
    pub const ALL: [Self; 3] = [Self::NonBreakingSpace, Self::Invisible, Self::Control];
    const NON_BREAKING_SPACES: [char; 3] = ['\u{A0}', '\u{202F}', '\u{2007}'];
    const INVISIBLE: [char; 6] = [
        '\u{200B}', '\u{200C}', '\u{200D}', '\u{2060}', '\u{FEFF}', '\u{AD}',
    ];
    /// Control characters that lay out text rather than hide in it.
    const LAYOUT: [char; 3] = ['\t', '\n', '\r'];
    const SPACE: &'static str = " ";
    const NOTHING: &'static str = "";

    pub fn includes(self, character: char) -> bool {
        match self {
            Self::NonBreakingSpace => Self::NON_BREAKING_SPACES.contains(&character),
            Self::Invisible => Self::INVISIBLE.contains(&character),
            Self::Control => character.is_control() && !Self::LAYOUT.contains(&character),
        }
    }

    pub fn is_in(self, text: &str) -> bool {
        text.chars().any(|character| self.includes(character))
    }

    /// The operation that repairs these characters.
    pub fn repair(self) -> NormalizeOp {
        match self {
            Self::NonBreakingSpace => NormalizeOp::NonBreakingSpaces,
            Self::Invisible => NormalizeOp::InvisibleCharacters,
            Self::Control => NormalizeOp::ControlCharacters,
        }
    }

    fn replacement(self) -> &'static str {
        match self {
            Self::NonBreakingSpace => Self::SPACE,
            Self::Invisible | Self::Control => Self::NOTHING,
        }
    }

    fn repaired(self, text: &str) -> String {
        let mut repaired = String::with_capacity(text.len());
        for character in text.chars() {
            if self.includes(character) {
                repaired.push_str(self.replacement());
            } else {
                repaired.push(character);
            }
        }
        repaired
    }
}

/// Runs of white space become one space and the ends are trimmed.
pub fn collapsed_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapLookup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
    #[serde(
        default = "case_insensitive_by_default",
        skip_serializing_if = "is_true"
    )]
    pub case_insensitive: bool,
    #[serde(default, skip_serializing_if = "UnmappedPolicy::is_default")]
    pub default: UnmappedPolicy,
}

impl MapLookup {
    pub(crate) const TABLE_ONLY: &'static str =
        "a map outside a recipe needs its `table`; map files are read only by recipes";
}

fn case_insensitive_by_default() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnmappedPolicy {
    #[default]
    Keep,
    Empty,
    Error,
}

impl UnmappedPolicy {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileFingerprint {
    pub path: PathBuf,
    pub sha256: ContentHash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedValue {
    pub text: String,
    pub unmapped: bool,
}

#[derive(Debug, Clone, Default)]
pub struct NormalizationChain {
    operations: Vec<Operation>,
    map_files: Vec<FileFingerprint>,
}

/// A `NormalizeOp` ready to run: patterns compiled and maps loaded.
#[derive(Debug, Clone)]
pub(crate) enum Operation {
    Trim,
    Lowercase,
    Uppercase,
    Replace { from: String, to: String },
    ReplaceWholeCell { from: String, to: String },
    RegexReplace { regex: Regex, with: String },
    Map(MapTable),
    Repair(HiddenCharacter),
    CollapseSpaces,
}

impl NormalizationChain {
    pub fn compile(ops: &[NormalizeOp], base_dir: &Path) -> Result<Self> {
        let mut chain = Self::default();
        for op in ops {
            let (operation, map_file) = Operation::compile(op, Some(base_dir))?;
            chain.map_files.extend(map_file);
            chain.operations.push(operation);
        }
        Ok(chain)
    }

    pub fn normalize(&self, value: &str) -> NormalizedValue {
        let mut normalized = NormalizedValue {
            text: value.to_string(),
            unmapped: false,
        };
        for operation in &self.operations {
            normalized = operation.apply(normalized);
        }
        normalized
    }

    pub fn map_files(&self) -> &[FileFingerprint] {
        &self.map_files
    }
}

impl Operation {
    /// Map files are read relative to `base_dir`; without one, only maps with a table compile.
    pub(crate) fn compile(
        op: &NormalizeOp,
        base_dir: Option<&Path>,
    ) -> Result<(Self, Option<FileFingerprint>)> {
        let operation = match op {
            NormalizeOp::Trim => Self::Trim,
            NormalizeOp::Lowercase => Self::Lowercase,
            NormalizeOp::Uppercase => Self::Uppercase,
            NormalizeOp::Replace {
                from,
                to,
                whole_cell: false,
            } => Self::Replace {
                from: from.clone(),
                to: to.clone(),
            },
            NormalizeOp::Replace {
                from,
                to,
                whole_cell: true,
            } => Self::ReplaceWholeCell {
                from: from.clone(),
                to: to.clone(),
            },
            NormalizeOp::RegexReplace {
                pattern,
                with,
                whole_cell,
            } => {
                let regex = if *whole_cell {
                    Regex::new(&format!(r"\A(?:{pattern})\z"))
                        .map_err(|error| SplitterError::invalid_pattern(pattern, error))?
                } else {
                    compile_regex(pattern)?
                };
                Self::RegexReplace {
                    regex,
                    with: with.clone(),
                }
            }
            NormalizeOp::Map(lookup) => {
                let (table, fingerprint) = MapTable::load(lookup, base_dir)?;
                return Ok((Self::Map(table), fingerprint));
            }
            NormalizeOp::NonBreakingSpaces => Self::Repair(HiddenCharacter::NonBreakingSpace),
            NormalizeOp::InvisibleCharacters => Self::Repair(HiddenCharacter::Invisible),
            NormalizeOp::ControlCharacters => Self::Repair(HiddenCharacter::Control),
            NormalizeOp::CollapseSpaces => Self::CollapseSpaces,
        };
        Ok((operation, None))
    }

    pub(crate) fn apply(&self, value: NormalizedValue) -> NormalizedValue {
        let text = match self {
            Self::Trim => value.text.trim().to_string(),
            Self::Lowercase => value.text.to_lowercase(),
            Self::Uppercase => value.text.to_uppercase(),
            Self::Replace { from, to } => value.text.replace(from.as_str(), to),
            Self::ReplaceWholeCell { from, to } if value.text == *from => to.clone(),
            Self::ReplaceWholeCell { .. } => return value,
            Self::RegexReplace { regex, with } => {
                regex.replace_all(&value.text, with.as_str()).into_owned()
            }
            Self::Map(table) => return table.lookup(value),
            Self::Repair(hidden) => hidden.repaired(&value.text),
            Self::CollapseSpaces => collapsed_spaces(&value.text),
        };
        NormalizedValue { text, ..value }
    }

    /// The text after the operation; an unmapped value stays as it is.
    pub(crate) fn applied_to(&self, text: &str) -> String {
        self.apply(NormalizedValue {
            text: text.to_string(),
            unmapped: false,
        })
        .text
    }
}

#[derive(Debug, Clone)]
pub(crate) struct MapTable {
    entries: BTreeMap<String, String>,
    case_insensitive: bool,
    unmapped: UnmappedPolicy,
}

impl MapTable {
    fn load(
        lookup: &MapLookup,
        base_dir: Option<&Path>,
    ) -> Result<(Self, Option<FileFingerprint>)> {
        let (raw_entries, fingerprint) = match (&lookup.table, &lookup.file, base_dir) {
            (Some(table), None, _) => (table.clone(), None),
            (None, Some(file), Some(base_dir)) => {
                let (entries, fingerprint) = Self::read_file(&base_dir.join(file), file)?;
                (entries, Some(fingerprint))
            }
            (None, Some(_), None) => {
                return Err(SplitterError::InvalidRecipe(
                    MapLookup::TABLE_ONLY.to_string(),
                ));
            }
            _ => {
                return Err(SplitterError::InvalidRecipe(
                    "a map needs exactly one of `table` or `file`".to_string(),
                ));
            }
        };
        let table = Self {
            case_insensitive: lookup.case_insensitive,
            unmapped: lookup.default,
            entries: BTreeMap::new(),
        };
        let entries = raw_entries
            .into_iter()
            .map(|(from, to)| (table.key(&from), to))
            .collect();
        Ok((Self { entries, ..table }, fingerprint))
    }

    fn read_file(
        path: &Path,
        recorded_path: &Path,
    ) -> Result<(BTreeMap<String, String>, FileFingerprint)> {
        let source = CsvSource::open(path, MAP_FILE_DELIMITER, &ReadingSettings::default())?;
        let mut entries = BTreeMap::new();
        for record in source.records() {
            let record = record?;
            let from = record.get(MAP_FROM_COLUMN).cloned().unwrap_or_default();
            let to = record.get(MAP_TO_COLUMN).cloned().unwrap_or_default();
            entries.insert(from, to);
        }
        let fingerprint = FileFingerprint {
            path: recorded_path.to_path_buf(),
            sha256: source.fingerprint().clone(),
        };
        Ok((entries, fingerprint))
    }

    fn key(&self, value: &str) -> String {
        if self.case_insensitive {
            value.trim().to_lowercase()
        } else {
            value.to_string()
        }
    }

    fn lookup(&self, value: NormalizedValue) -> NormalizedValue {
        match self.entries.get(&self.key(&value.text)) {
            Some(mapped) => NormalizedValue {
                text: mapped.clone(),
                ..value
            },
            None => match self.unmapped {
                UnmappedPolicy::Keep => value,
                UnmappedPolicy::Empty => NormalizedValue {
                    text: String::new(),
                    ..value
                },
                UnmappedPolicy::Error => NormalizedValue {
                    unmapped: true,
                    ..value
                },
            },
        }
    }
}
