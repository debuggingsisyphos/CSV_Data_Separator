use crate::error::Result;
use crate::normalize::{MapLookup, NormalizeOp, Operation, UnmappedPolicy};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A change to the cells as the file is read, before anything else sees them: one
/// `NormalizeOp` for all columns, all but some, or only some. Written like a recipe's
/// operation, with `columns = [...]` or `except = [...]` next to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Map<String, Value>")]
pub struct PreparationRule {
    #[serde(flatten)]
    pub op: NormalizeOp,
    #[serde(flatten)]
    pub scope: ColumnScope,
}

impl PreparationRule {
    pub fn for_all_columns(op: NormalizeOp) -> Self {
        Self {
            op,
            scope: ColumnScope::all(),
        }
    }

    pub fn for_column(op: NormalizeOp, column: &str) -> Self {
        Self {
            op,
            scope: ColumnScope::Columns(vec![column.to_string()]),
        }
    }

    /// A map in a preparation rule brings its table along and keeps values it does not know.
    fn check(self) -> std::result::Result<Self, String> {
        if let NormalizeOp::Map(lookup) = &self.op {
            if lookup.table.is_none() {
                return Err(MapLookup::TABLE_ONLY.to_string());
            }
            if lookup.default == UnmappedPolicy::Error {
                return Err("a map in a preparation rule keeps or empties unknown values".into());
            }
        }
        Ok(self)
    }
}

impl fmt::Display for PreparationRule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}, {}", self.op, self.scope)
    }
}

const ONLY_THE_OP_KEY: usize = 1;

impl TryFrom<Map<String, Value>> for PreparationRule {
    type Error = String;

    fn try_from(mut fields: Map<String, Value>) -> std::result::Result<Self, Self::Error> {
        let scope_fields: Map<String, Value> = ScopeKeys::NAMES
            .iter()
            .filter_map(|name| Some((name.to_string(), fields.remove(*name)?)))
            .collect();
        let scope = serde_json::from_value(Value::Object(scope_fields))
            .map_err(|error| error.to_string())?;
        let given_keys = fields.len();
        let op: NormalizeOp =
            serde_json::from_value(Value::Object(fields)).map_err(|error| error.to_string())?;
        if !op.has_settings() && given_keys > ONLY_THE_OP_KEY {
            return Err(format!(
                "`{}` takes nothing but `columns` or `except`",
                op.name()
            ));
        }
        Self { op, scope }.check()
    }
}

/// The columns a preparation rule changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ScopeKeys", into = "ScopeKeys")]
pub enum ColumnScope {
    /// Every column but the excepted, also the columns of later files.
    AllColumns {
        except: Vec<String>,
    },
    Columns(Vec<String>),
}

impl ColumnScope {
    pub fn all() -> Self {
        Self::AllColumns { except: Vec::new() }
    }

    pub fn applies_to(&self, column: &str) -> bool {
        let named = |names: &[String]| names.iter().any(|name| name == column);
        match self {
            Self::AllColumns { except } => !named(except),
            Self::Columns(names) => named(names),
        }
    }

    /// The columns the scope names, to be found in a file.
    pub fn named_columns(&self) -> &[String] {
        match self {
            Self::AllColumns { except } => except,
            Self::Columns(names) => names,
        }
    }
}

impl fmt::Display for ColumnScope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AllColumns { except } if except.is_empty() => formatter.write_str("all columns"),
            Self::AllColumns { except } => {
                write!(formatter, "all columns but {}", except.join(", "))
            }
            Self::Columns(names) => formatter.write_str(&names.join(", ")),
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScopeKeys {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    columns: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    except: Vec<String>,
}

impl ScopeKeys {
    const NAMES: [&'static str; 2] = ["columns", "except"];
}

impl TryFrom<ScopeKeys> for ColumnScope {
    type Error = &'static str;

    fn try_from(keys: ScopeKeys) -> std::result::Result<Self, Self::Error> {
        match (keys.columns, keys.except) {
            (Some(_), except) if !except.is_empty() => {
                Err("a rule names either the `columns` it changes or those it `except`s")
            }
            (Some(columns), _) if columns.is_empty() => Err("`columns` names no column"),
            (Some(columns), _) => Ok(Self::Columns(columns)),
            (None, except) => Ok(Self::AllColumns { except }),
        }
    }
}

impl From<ColumnScope> for ScopeKeys {
    fn from(scope: ColumnScope) -> Self {
        match scope {
            ColumnScope::AllColumns { except } => Self {
                columns: None,
                except,
            },
            ColumnScope::Columns(columns) => Self {
                columns: Some(columns),
                except: Vec::new(),
            },
        }
    }
}

/// The preparation rules compiled for the columns of one file: for each column, the rules whose
/// scope covers it, in their order.
#[derive(Debug, Clone, Default)]
pub struct Preparation {
    operations: Vec<Operation>,
    rules_by_column: Vec<Vec<usize>>,
}

impl Preparation {
    pub fn for_columns(rules: &[PreparationRule], columns: &[String]) -> Result<Self> {
        let operations = rules
            .iter()
            .map(|rule| Operation::compile(&rule.op, None).map(|(operation, _)| operation))
            .collect::<Result<_>>()?;
        let rules_by_column = columns
            .iter()
            .map(|column| {
                (0..rules.len())
                    .filter(|&rule| rules[rule].scope.applies_to(column))
                    .collect()
            })
            .collect();
        Ok(Self {
            operations,
            rules_by_column,
        })
    }

    pub fn prepared(&self, fields: Vec<String>) -> Vec<String> {
        fields
            .into_iter()
            .enumerate()
            .map(|(column, cell)| self.prepare(column, cell, |_| {}))
            .collect()
    }

    /// The cell after the rules for its column; `changed_by` hears of each rule that changed it.
    pub fn prepare(
        &self,
        column: usize,
        cell: String,
        mut changed_by: impl FnMut(usize),
    ) -> String {
        let Some(rules) = self.rules_by_column.get(column) else {
            return cell;
        };
        rules.iter().fold(cell, |cell, &rule| {
            let prepared = self.operations[rule].applied_to(&cell);
            if prepared != cell {
                changed_by(rule);
            }
            prepared
        })
    }
}

/// A cell of the data rows: the row counted from 0 below the header, rows left out not counted,
/// and the column's position among the columns read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellPosition {
    pub row: usize,
    pub column: usize,
}

/// Which cells each preparation rule changes: positions only, the values stay in the file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChangeIndex {
    columns: Vec<String>,
    cells_by_rule: Vec<Vec<CellPosition>>,
}

impl ChangeIndex {
    pub(crate) fn new(rules: usize, columns: &[String]) -> Self {
        Self {
            columns: columns.to_vec(),
            cells_by_rule: vec![Vec::new(); rules],
        }
    }

    pub(crate) fn note(&mut self, rule: usize, cell: CellPosition) {
        self.cells_by_rule[rule].push(cell);
    }

    pub fn rules(&self) -> usize {
        self.cells_by_rule.len()
    }

    pub fn cells_changed_by(&self, rule: usize) -> &[CellPosition] {
        &self.cells_by_rule[rule]
    }

    /// How many cells of each column the rule changes, columns it leaves alone left out.
    pub fn counts_by_column(&self, rule: usize) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for cell in &self.cells_by_rule[rule] {
            *counts.entry(self.columns[cell.column].clone()).or_default() += 1;
        }
        counts
    }

    /// Every changed cell once, in reading order: the stops for jumping from change to change.
    pub fn changed_cells(&self) -> Vec<CellPosition> {
        let cells: BTreeSet<CellPosition> = self.cells_by_rule.iter().flatten().copied().collect();
        cells.into_iter().collect()
    }

    pub fn is_empty(&self) -> bool {
        self.cells_by_rule.iter().all(Vec::is_empty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule_from(text: &str) -> std::result::Result<PreparationRule, String> {
        toml_edit::de::from_str(text).map_err(|error| error.to_string())
    }

    #[test]
    fn a_rule_is_written_as_its_operation_and_scope() {
        let rule = PreparationRule {
            op: NormalizeOp::Replace {
                from: "n/a".into(),
                to: String::new(),
                whole_cell: true,
            },
            scope: ColumnScope::Columns(vec!["Hersteller".into()]),
        };
        let text = toml_edit::ser::to_string(&rule).unwrap();
        assert!(text.contains("op = \"replace\""), "{text}");
        assert!(text.contains("whole_cell = true"), "{text}");
        assert!(text.contains("columns = [\"Hersteller\"]"), "{text}");
        assert_eq!(rule_from(&text).unwrap(), rule);
    }

    #[test]
    fn a_rule_for_all_columns_writes_no_scope() {
        let rule = PreparationRule::for_all_columns(NormalizeOp::NonBreakingSpaces);
        let text = toml_edit::ser::to_string(&rule).unwrap();
        assert_eq!(text.trim(), "op = \"non_breaking_spaces\"");
        assert_eq!(rule_from(&text).unwrap(), rule);
    }

    #[test]
    fn scopes_cover_their_columns() {
        let except = rule_from("op = \"trim\"\nexcept = [\"Preis\"]").unwrap();
        assert!(except.scope.applies_to("Bezeichnung"));
        assert!(!except.scope.applies_to("Preis"));
        let only = rule_from("op = \"trim\"\ncolumns = [\"Preis\"]").unwrap();
        assert!(only.scope.applies_to("Preis"));
        assert!(!only.scope.applies_to("Bezeichnung"));
    }

    #[test]
    fn unusable_rules_are_rejected() {
        assert!(rule_from("op = \"trim\"\ncolumns = [\"A\"]\nexcept = [\"B\"]").is_err());
        assert!(rule_from("op = \"trim\"\ncolumns = []").is_err());
        assert!(rule_from("op = \"map\"\nfile = \"maps/x.csv\"").is_err());
        assert!(rule_from("op = \"map\"\ndefault = \"error\"\ntable = { a = \"b\" }").is_err());
        assert!(rule_from("op = \"shout\"").is_err());
        assert!(rule_from("op = \"trim\"\ncolums = [\"A\"]").is_err());
        assert!(rule_from("op = \"replace\"\nfrom = \"a\"\nto = \"\"\nwhole = true").is_err());
    }

    #[test]
    fn each_column_gets_the_rules_that_cover_it_in_order() {
        let rules = vec![
            rule_from("op = \"replace\"\nfrom = \"n/a\"\nto = \"\"\nwhole_cell = true").unwrap(),
            rule_from("op = \"uppercase\"\ncolumns = [\"Code\"]").unwrap(),
        ];
        let columns = vec!["Code".to_string(), "Name".to_string()];
        let preparation = Preparation::for_columns(&rules, &columns).unwrap();
        let cells = |fields: [&str; 2]| fields.map(String::from).to_vec();
        assert_eq!(
            preparation.prepared(cells(["ab", "n/a"])),
            cells(["AB", ""])
        );
        assert_eq!(
            preparation.prepared(cells(["n/a", "a n/a"])),
            cells(["", "a n/a"])
        );
    }
}
