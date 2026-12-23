use crate::csv_source::{CsvDialect, TextEncoding};
use crate::error::{Result, SplitterError};
use crate::identity::{ProposalId, RecipeId, StepId, now_timestamp};
use crate::normalize::NormalizeOp;
use crate::problem::TextPosition;
use crate::reading::ReadingSettings;
use crate::rule::RuleDefinition;
use crate::split::CompiledRecipe;
use crate::step::{ProposalKind, Step};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use toml_edit::{DocumentMut, Item, Value};

/// The newest recipe format, needed when a step reads a column another step extracts.
pub const RECIPE_FORMAT_VERSION: u32 = 2;
/// The format of recipes whose steps all read the input column, as older versions know it.
const UNLINKED_FORMAT_VERSION: u32 = 1;
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");
const RESIDUAL_SUFFIX: &str = "_Rest";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub format_version: u32,
    pub engine_version: String,
    pub id: RecipeId,
    pub name: String,
    pub created: String,
    pub order: Vec<StepId>,
    pub input: InputSettings,
    pub output: OutputSettings,
    #[serde(default)]
    pub steps: BTreeMap<StepId, Step>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub declined: BTreeMap<ProposalId, DeclinedProposal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputSettings {
    pub column: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_column: Option<String>,
    pub delimiter: char,
    pub encoding: TextEncoding,
    #[serde(default = "has_header_by_default")]
    pub has_header: bool,
    /// Runs of spaces become one space and the ends are trimmed before splitting.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clean_spaces: bool,
    /// How the file was read when the recipe was saved, where that differs from the default;
    /// outside a project `apply` reads files this way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<ReadingSettings>,
    /// What the reading's preparation rules did to the column's cells when the recipe was
    /// saved. For information: the rules run from the reading, not from here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prepared_with: Vec<NormalizeOp>,
}

fn has_header_by_default() -> bool {
    true
}

impl InputSettings {
    pub fn new(column: &str, key_column: Option<String>, dialect: CsvDialect) -> Self {
        Self {
            column: column.to_string(),
            key_column,
            delimiter: dialect.delimiter as char,
            encoding: dialect.encoding,
            has_header: true,
            clean_spaces: false,
            reading: None,
            prepared_with: Vec::new(),
        }
    }

    /// Remembers how the file was read and what prepared the column's cells; its key column is
    /// a setting of the recipe itself.
    pub fn remember_reading(&mut self, reading: &ReadingSettings) {
        let settings = ReadingSettings {
            key_column: None,
            ..reading.without_rules()
        };
        self.reading = (settings != ReadingSettings::default()).then_some(settings);
        self.prepared_with = reading.ops_for(&self.column).cloned().collect();
    }

    /// What prepared the column's cells when the recipe was saved and this reading leaves out.
    pub fn missing_preparation(&self, reading: &ReadingSettings) -> Vec<NormalizeOp> {
        let applied: Vec<&NormalizeOp> = reading.ops_for(&self.column).collect();
        self.prepared_with
            .iter()
            .filter(|op| !applied.contains(op))
            .cloned()
            .collect()
    }

    /// The cell as the steps see it.
    pub fn read_cell<'a>(&self, cell: &'a str) -> Cow<'a, str> {
        if !self.clean_spaces {
            return Cow::Borrowed(cell);
        }
        Cow::Owned(crate::normalize::collapsed_spaces(cell))
    }

    pub fn dialect(&self) -> CsvDialect {
        CsvDialect {
            delimiter: self.delimiter as u8,
            encoding: self.encoding,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutputSettings {
    #[serde(default)]
    pub placement: Placement,
    pub residual_column: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    #[default]
    AfterSource,
    End,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeclinedProposal {
    pub kind: ProposalKind,
    #[serde(flatten)]
    pub rule: RuleDefinition,
    pub by: String,
    pub at: String,
}

impl Recipe {
    pub fn new(name: &str, input: InputSettings) -> Self {
        let residual_column = format!("{}{RESIDUAL_SUFFIX}", input.column);
        Self {
            format_version: UNLINKED_FORMAT_VERSION,
            engine_version: ENGINE_VERSION.to_string(),
            id: RecipeId::generate(),
            name: name.to_string(),
            created: now_timestamp(),
            order: Vec::new(),
            input,
            output: OutputSettings {
                placement: Placement::default(),
                residual_column,
            },
            steps: BTreeMap::new(),
            declined: BTreeMap::new(),
        }
    }

    /// Whether nothing was decided in it yet.
    pub fn is_untouched(&self) -> bool {
        self.steps.is_empty() && self.declined.is_empty() && !self.has_named_residual()
    }

    pub fn has_named_residual(&self) -> bool {
        self.output.residual_column != format!("{}{RESIDUAL_SUFFIX}", self.input.column)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|error| SplitterError::io(path, error))?;
        Self::from_toml(&text, path)
    }

    pub fn from_toml(text: &str, origin: &Path) -> Result<Self> {
        let document: DocumentMut = text.parse().map_err(|error: toml_edit::TomlError| {
            SplitterError::syntax(origin, text, error.span(), error.message())
        })?;
        let document = RecipeMigration::upgrade(document)?;
        RecipeMigration::check_step_keys(&document)?;
        let mut recipe: Self = toml_edit::de::from_document(document)
            .map_err(|error| SplitterError::syntax(origin, text, error.span(), error.message()))?;
        recipe.validate_structure()?;
        recipe.update_format_version();
        recipe.check_patterns(origin, text)?;
        Ok(recipe)
    }

    /// A pattern that does not compile is named with its step and where it stands in the file.
    fn check_patterns(&self, origin: &Path, text: &str) -> Result<()> {
        for (id, step) in self.ordered_steps() {
            let Err(SplitterError::InvalidPattern { pattern, reason }) = step.rule().compile()
            else {
                continue;
            };
            let written = [Some(pattern.as_str()), step.rule().pattern.as_deref()];
            let position = written
                .into_iter()
                .flatten()
                .find_map(|pattern| text.find(pattern))
                .map(|byte| TextPosition::of_byte(text, byte));
            let step = match step.output_column() {
                Some(column) => format!("{id} ({column})"),
                None => id.to_string(),
            };
            return Err(SplitterError::InvalidStepPattern {
                path: origin.to_path_buf(),
                step,
                reason,
                position,
            });
        }
        Ok(())
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)
                .map_err(|error| SplitterError::io(directory, error))?;
        }
        crate::replacing_file::ReplacingFile::write_all_to(path, self.to_toml().as_bytes())
    }

    pub fn to_toml(&self) -> String {
        let plain =
            toml_edit::ser::to_string_pretty(self).expect("a recipe always serializes to TOML");
        CompactLayout::apply(&plain)
    }

    /// Keeps the oldest format the recipe fits in, so that versions that know it can read it.
    fn update_format_version(&mut self) {
        self.format_version = if self.has_linked_steps() {
            RECIPE_FORMAT_VERSION
        } else {
            UNLINKED_FORMAT_VERSION
        };
    }

    pub fn ordered_steps(&self) -> impl Iterator<Item = (&StepId, &Step)> {
        self.order
            .iter()
            .filter_map(|id| self.steps.get(id).map(|step| (id, step)))
    }

    pub fn add_step(&mut self, step: Step) -> StepId {
        let id = StepId::generate();
        self.steps.insert(id.clone(), step);
        self.order.push(id.clone());
        self.update_format_version();
        id
    }

    pub fn step(&self, id: &StepId) -> Result<&Step> {
        self.steps
            .get(id)
            .ok_or_else(|| SplitterError::decision(format!("the recipe has no step '{id}'")))
    }

    /// Removes a step and those that read its column.
    pub fn remove_step(&mut self, id: &StepId) -> Result<()> {
        self.step(id)?;
        *self = self.without_step(id);
        self.update_format_version();
        Ok(())
    }

    /// Puts a changed step in the place of the step it changes, keeping its id and position;
    /// the steps that read its column follow it to its new name.
    pub fn replace_step(&mut self, id: &StepId, step: Step) -> Result<()> {
        let former = self.step(id)?.clone();
        self.relink_readers(&former, &step)?;
        self.steps.insert(id.clone(), step);
        self.update_format_version();
        Ok(())
    }

    pub fn output_columns(&self) -> Vec<&str> {
        self.ordered_steps()
            .filter_map(|(_, step)| step.output_column())
            .collect()
    }

    pub fn decline(&mut self, id: ProposalId, declined: DeclinedProposal) {
        self.declined.insert(id, declined);
    }

    pub fn is_declined(&self, id: &ProposalId) -> bool {
        self.declined.contains_key(id)
    }

    pub fn compile(&self, base_dir: &Path) -> Result<CompiledRecipe> {
        self.validate_structure()?;
        CompiledRecipe::new(self, base_dir)
    }

    pub fn validate_structure(&self) -> Result<()> {
        if !self.input.has_header {
            return Err(invalid(
                "`has_header = false` is not supported: the input needs a header row naming its columns",
            ));
        }
        let ordered: BTreeSet<&StepId> = self.order.iter().collect();
        let stored: BTreeSet<&StepId> = self.steps.keys().collect();
        if ordered.len() != self.order.len() || ordered != stored {
            return Err(invalid("`order` must list every step exactly once"));
        }
        let mut names = BTreeSet::new();
        for (id, step) in self.ordered_steps() {
            if matches!(step, Step::ExtractFlag(_)) && step.rule().values.is_some() {
                return Err(invalid(&format!(
                    "step {id}: `values` is only allowed on extract_value and ignore steps"
                )));
            }
            if let Some(name) = step.output_column() {
                if name.trim().is_empty() {
                    return Err(invalid(&format!("step {id} has an empty name")));
                }
                if !names.insert(name) || name == self.output.residual_column {
                    return Err(invalid(&format!(
                        "the output column '{name}' is defined twice"
                    )));
                }
            }
        }
        if self.output.residual_column.trim().is_empty() {
            return Err(invalid("the residual column needs a name"));
        }
        self.steps_in_reading_order().map(drop)
    }

    pub fn validate_against(&self, headers: &[String]) -> Result<()> {
        let has_header = |name: &str| headers.iter().any(|header| header == name);
        if !has_header(&self.input.column) {
            return Err(SplitterError::MissingColumn(self.input.column.clone()));
        }
        if let Some(key) = &self.input.key_column {
            if !has_header(key) {
                return Err(SplitterError::MissingColumn(key.clone()));
            }
        }
        let new_columns = self
            .output_columns()
            .into_iter()
            .chain([self.output.residual_column.as_str()]);
        for name in new_columns {
            if has_header(name) {
                return Err(invalid(&format!(
                    "the output column '{name}' already exists in the input"
                )));
            }
        }
        Ok(())
    }
}

fn invalid(message: &str) -> SplitterError {
    SplitterError::InvalidRecipe(message.to_string())
}

struct RecipeMigration;

impl RecipeMigration {
    const FORMAT_VERSION_KEY: &'static str = "format_version";
    const OLDEST_SUPPORTED_VERSION: u32 = 1;

    fn upgrade(document: DocumentMut) -> Result<DocumentMut> {
        let found = document
            .get(Self::FORMAT_VERSION_KEY)
            .and_then(Item::as_integer)
            .and_then(|version| u32::try_from(version).ok())
            .ok_or_else(|| invalid("`format_version` is missing or not a number"))?;
        if found > RECIPE_FORMAT_VERSION {
            return Err(SplitterError::UnsupportedFormat {
                found,
                supported: RECIPE_FORMAT_VERSION,
            });
        }
        if found < Self::OLDEST_SUPPORTED_VERSION {
            return Err(invalid(&format!("format version {found} is not supported")));
        }
        Ok(document)
    }

    fn check_step_keys(document: &DocumentMut) -> Result<()> {
        let Some(steps) = document.get("steps").and_then(Item::as_table_like) else {
            return Ok(());
        };
        for (id, step) in steps.iter() {
            let Some(step) = step.as_table_like() else {
                continue;
            };
            let step_type = step.get("type").and_then(Item::as_str).unwrap_or_default();
            let mut keys = step.iter().map(|(key, _)| key);
            if let Some(unknown) = keys.find(|key| !Step::is_known_key(step_type, key)) {
                return Err(invalid(&format!(
                    "step {id}: unknown key `{unknown}` for a step of type '{step_type}'"
                )));
            }
        }
        Ok(())
    }
}

struct CompactLayout;

impl CompactLayout {
    const INLINE_KEYS: [&'static str; 4] = ["aliases", "range", "origin", "stats"];
    const LIST_KEY: &'static str = "normalize";
    const INPUT_KEY: &'static str = "input";
    const PREPARED_WITH_KEY: &'static str = "prepared_with";
    const LIST_INDENT: &'static str = "\n    ";
    const KEY_SUFFIX: &'static str = " ";

    fn apply(plain: &str) -> String {
        let mut document: DocumentMut = plain.parse().expect("serialized recipes are valid TOML");
        if let Some(input) = document
            .get_mut(Self::INPUT_KEY)
            .and_then(Item::as_table_mut)
        {
            if let Some(prepared_with) = input.get_mut(Self::PREPARED_WITH_KEY) {
                Self::inline_list(prepared_with);
                Self::space_before_equals(input);
            }
        }
        if let Some(steps) = document.get_mut("steps").and_then(Item::as_table_mut) {
            for (_, step) in steps.iter_mut() {
                if let Some(step) = step.as_table_mut() {
                    for key in Self::INLINE_KEYS {
                        if let Some(item) = step.get_mut(key) {
                            Self::inline_table(item);
                        }
                    }
                    if let Some(item) = step.get_mut(Self::LIST_KEY) {
                        Self::inline_list(item);
                    }
                    Self::space_before_equals(step);
                }
            }
        }
        document.to_string()
    }

    fn space_before_equals(step: &mut toml_edit::Table) {
        let keys: Vec<String> = step.iter().map(|(key, _)| key.to_string()).collect();
        for key in keys {
            if let Some(mut key) = step.key_mut(&key) {
                key.leaf_decor_mut().set_suffix(Self::KEY_SUFFIX);
            }
        }
    }

    fn inline_table(item: &mut Item) {
        let Item::Table(table) = std::mem::take(item) else {
            return;
        };
        let mut inline = table.into_inline_table();
        for (_, value) in inline.iter_mut() {
            if let Value::Array(array) = value {
                array.fmt();
            }
        }
        *item = Item::Value(Value::InlineTable(inline));
    }

    fn inline_list(item: &mut Item) {
        let Item::ArrayOfTables(tables) = std::mem::take(item) else {
            return;
        };
        let mut list = tables.into_array();
        for entry in list.iter_mut() {
            entry.decor_mut().set_prefix(Self::LIST_INDENT);
        }
        list.set_trailing("\n");
        list.set_trailing_comma(true);
        *item = Item::Value(Value::Array(list));
    }
}
