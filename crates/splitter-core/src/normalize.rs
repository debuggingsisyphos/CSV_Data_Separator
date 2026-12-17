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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum NormalizeOp {
    Trim,
    Lowercase,
    Uppercase,
    Replace { from: String, to: String },
    RegexReplace { pattern: String, with: String },
    Map(MapLookup),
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

#[derive(Debug, Clone)]
enum Operation {
    Trim,
    Lowercase,
    Uppercase,
    Replace { from: String, to: String },
    RegexReplace { regex: Regex, with: String },
    Map(MapTable),
}

impl NormalizationChain {
    pub fn compile(ops: &[NormalizeOp], base_dir: &Path) -> Result<Self> {
        let mut chain = Self::default();
        for op in ops {
            let operation = match op {
                NormalizeOp::Trim => Operation::Trim,
                NormalizeOp::Lowercase => Operation::Lowercase,
                NormalizeOp::Uppercase => Operation::Uppercase,
                NormalizeOp::Replace { from, to } => Operation::Replace {
                    from: from.clone(),
                    to: to.clone(),
                },
                NormalizeOp::RegexReplace { pattern, with } => Operation::RegexReplace {
                    regex: compile_regex(pattern)?,
                    with: with.clone(),
                },
                NormalizeOp::Map(lookup) => {
                    let (table, fingerprint) = MapTable::load(lookup, base_dir)?;
                    chain.map_files.extend(fingerprint);
                    Operation::Map(table)
                }
            };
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
    fn apply(&self, value: NormalizedValue) -> NormalizedValue {
        let text = match self {
            Self::Trim => value.text.trim().to_string(),
            Self::Lowercase => value.text.to_lowercase(),
            Self::Uppercase => value.text.to_uppercase(),
            Self::Replace { from, to } => value.text.replace(from.as_str(), to),
            Self::RegexReplace { regex, with } => {
                regex.replace_all(&value.text, with.as_str()).into_owned()
            }
            Self::Map(table) => return table.lookup(value),
        };
        NormalizedValue { text, ..value }
    }
}

#[derive(Debug, Clone)]
struct MapTable {
    entries: BTreeMap<String, String>,
    case_insensitive: bool,
    unmapped: UnmappedPolicy,
}

impl MapTable {
    fn load(lookup: &MapLookup, base_dir: &Path) -> Result<(Self, Option<FileFingerprint>)> {
        let (raw_entries, fingerprint) = match (&lookup.table, &lookup.file) {
            (Some(table), None) => (table.clone(), None),
            (None, Some(file)) => {
                let (entries, fingerprint) = Self::read_file(&base_dir.join(file), file)?;
                (entries, Some(fingerprint))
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
