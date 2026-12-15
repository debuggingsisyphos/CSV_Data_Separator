use crate::messages;
use crate::widgets::VALUE_SEPARATOR;
use anyhow::Context as _;
use splitter_core::project::Project;
use splitter_core::{
    Checklist, ColumnProgress, ColumnSample, ColumnVerdict, CsvSource, DecisionLog,
    DialectOverrides, InputSettings, Recipe, RecipeShelf, ReviewSession, SessionInput,
    SourceProfile, Tokenizer, Workspace,
};
use std::path::{Path, PathBuf};

pub struct OpenedCsv {
    pub path: PathBuf,
    pub workspace: Workspace,
    pub source: CsvSource,
    pub profile: SourceProfile,
}

impl OpenedCsv {
    const GOLD_EXTENSION: &'static str = "gold.csv";

    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let directory = Self::directory_of(path);
        let workspace = Workspace::locate(&directory);
        let source = workspace.open_csv(path, DialectOverrides::default())?;
        let profile = source.profile()?;
        Ok(Self {
            path: path.to_path_buf(),
            workspace,
            source,
            profile,
        })
    }

    fn directory_of(path: &Path) -> PathBuf {
        match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        }
    }

    pub fn directory(&self) -> PathBuf {
        Self::directory_of(&self.path)
    }

    pub fn gold_file(&self) -> Option<PathBuf> {
        Some(self.path.with_extension(Self::GOLD_EXTENSION)).filter(|path| path.is_file())
    }

    pub fn sample_values(&self, column: &str, count: usize) -> anyhow::Result<Vec<String>> {
        let values = self.source.column_values(column)?;
        Ok(ColumnSample::evenly_spaced(column, values, count)
            .cells()
            .to_vec())
    }

    pub fn filled_share(&self, column: &str) -> f64 {
        self.profile
            .columns
            .iter()
            .find(|profile| profile.name == column)
            .map(|profile| self.profile.filled_share(profile))
            .unwrap_or_default()
    }

    pub fn create_project(&mut self, folder: &Path) -> anyhow::Result<()> {
        self.workspace = Workspace::of_project(Project::init(folder)?);
        Ok(())
    }

    pub fn describe(&self) -> String {
        let dialect = self.source.dialect();
        [
            dialect.encoding.label().to_string(),
            format!("{} \"{}\"", messages::DELIMITER, dialect.delimiter_label()),
            format!("{} {}", self.profile.rows, messages::ROWS),
        ]
        .join(VALUE_SEPARATOR)
    }
}

pub enum RecipeStatus {
    New,
    Existing(Box<Recipe>),
    Unreadable(String),
}

pub struct RecipeCheck {
    pub path: PathBuf,
    pub status: RecipeStatus,
}

impl RecipeCheck {
    fn of(path: PathBuf) -> Self {
        let status = if !path.exists() {
            RecipeStatus::New
        } else {
            match Recipe::load(&path) {
                Ok(recipe) => RecipeStatus::Existing(Box::new(recipe)),
                Err(error) => RecipeStatus::Unreadable(error.to_string()),
            }
        };
        Self { path, status }
    }

    pub fn existing(&self) -> Option<&Recipe> {
        match &self.status {
            RecipeStatus::Existing(recipe) => Some(recipe),
            _ => None,
        }
    }

    pub fn name(&self) -> String {
        self.path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn label(&self) -> String {
        let state = match &self.status {
            RecipeStatus::New => messages::NEW.to_string(),
            RecipeStatus::Existing(recipe) => format!("{} {}", recipe.steps.len(), messages::STEPS),
            RecipeStatus::Unreadable(_) => messages::UNREADABLE.to_string(),
        };
        format!("{}{VALUE_SEPARATOR}{state}", self.name())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColumnState {
    ToCheck,
    LooksFine,
    InProgress,
    Split,
    Kept,
}

impl ColumnState {
    pub fn is_settled(self) -> bool {
        matches!(self, Self::Split | Self::Kept)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ToCheck => messages::TEXT_TO_SPLIT,
            Self::LooksFine => messages::LOOKS_FINE,
            Self::InProgress => messages::IN_PROGRESS,
            Self::Split => messages::SPLIT_STATE,
            Self::Kept => messages::KEPT,
        }
    }
}

/// A column of the opened file and what is known or decided about it.
pub struct FileColumn {
    pub name: String,
    pub filled: f64,
    pub parts_per_value: f64,
    compound: bool,
    progress: ColumnProgress,
    pub verdict: Option<ColumnVerdict>,
}

impl FileColumn {
    pub fn state(&self) -> ColumnState {
        match (&self.verdict, self.progress) {
            (Some(ColumnVerdict::Keep), _) => ColumnState::Kept,
            (Some(ColumnVerdict::Split { done: true, .. }), _) => ColumnState::Split,
            (Some(ColumnVerdict::Split { done: false, .. }), _) => ColumnState::InProgress,
            (None, ColumnProgress::Finished) => ColumnState::Split,
            (None, ColumnProgress::Started) => ColumnState::InProgress,
            (None, ColumnProgress::Open) if self.compound => ColumnState::ToCheck,
            (None, ColumnProgress::Open) => ColumnState::LooksFine,
        }
    }

    pub fn recipe_name(&self) -> Option<&str> {
        match &self.verdict {
            Some(ColumnVerdict::Split { recipe, .. }) => Some(recipe),
            _ => None,
        }
    }
}

/// The columns of one file worked through like a to-do list: each is kept as it is or split with
/// a recipe. Verdicts are saved in the project's checklist and logged.
pub struct FileChecks {
    pub opened: OpenedCsv,
    pub key_column: Option<String>,
    columns: Vec<FileColumn>,
    file_key: String,
    checklist: Checklist,
    log: Option<DecisionLog>,
    shelf: RecipeShelf,
    selected: Option<String>,
    recipes: Vec<RecipeCheck>,
    recipe: usize,
}

impl FileChecks {
    pub fn new(opened: OpenedCsv) -> anyhow::Result<Self> {
        let workspace = &opened.workspace;
        let checklist = workspace.checklist()?;
        let file_key = workspace.project_path(&opened.path);
        let mut columns: Vec<FileColumn> = opened
            .source
            .columns_by_parts(&Tokenizer::default())?
            .into_iter()
            .map(|parts| FileColumn {
                filled: opened.filled_share(&parts.column),
                compound: parts.is_compound(),
                progress: workspace.column_progress(&opened.source, &parts.column),
                verdict: checklist.verdict(&file_key, &parts.column).cloned(),
                parts_per_value: parts.parts_per_value,
                name: parts.column,
            })
            .collect();
        let header_order = |column: &FileColumn| opened.source.column_index(&column.name).ok();
        columns.sort_by_key(|column| header_order(column));
        Ok(Self {
            shelf: workspace.recipe_shelf(),
            key_column: None,
            columns,
            file_key,
            checklist,
            log: None,
            selected: None,
            recipes: Vec::new(),
            recipe: 0,
            opened,
        })
    }

    pub fn columns(&self) -> &[FileColumn] {
        &self.columns
    }

    /// Columns in a given state, text with the most parts per value first.
    pub fn columns_in(&self, state: ColumnState) -> Vec<&FileColumn> {
        let mut columns: Vec<&FileColumn> = self
            .columns
            .iter()
            .filter(|column| column.state() == state)
            .collect();
        columns.sort_by(|left, right| right.parts_per_value.total_cmp(&left.parts_per_value));
        columns
    }

    pub fn settled(&self) -> usize {
        self.columns
            .iter()
            .filter(|column| column.state().is_settled())
            .count()
    }

    pub fn settled_share(&self) -> f64 {
        if self.columns.is_empty() {
            0.0
        } else {
            self.settled() as f64 / self.columns.len() as f64
        }
    }

    pub fn is_finished(&self) -> bool {
        self.settled() == self.columns.len()
    }

    /// Reads the project's files again, e.g. after a project was created; verdicts made so far
    /// are carried over into its checklist.
    pub fn reload(&mut self) -> anyhow::Result<()> {
        let workspace = &self.opened.workspace;
        self.checklist = workspace.checklist()?;
        self.file_key = workspace.project_path(&self.opened.path);
        self.shelf = workspace.recipe_shelf();
        self.log = None;
        for column in &mut self.columns {
            column.progress = workspace.column_progress(&self.opened.source, &column.name);
            if let Some(verdict) = &column.verdict {
                self.checklist
                    .set_verdict(&self.file_key, &column.name, Some(verdict.clone()));
            }
        }
        workspace.save_checklist(&self.checklist)?;
        if let Some(selected) = self.selected.clone() {
            self.select(&selected);
        }
        Ok(())
    }

    pub fn selected(&self) -> Option<&FileColumn> {
        let selected = self.selected.as_deref()?;
        self.columns.iter().find(|column| column.name == selected)
    }

    /// Selects the next column that needs a decision: text to split first, then unfinished ones.
    pub fn select_next(&mut self) {
        let next = [ColumnState::ToCheck, ColumnState::InProgress]
            .into_iter()
            .find_map(|state| {
                self.columns_in(state)
                    .first()
                    .map(|column| column.name.clone())
            });
        match next {
            Some(column) => self.select(&column),
            None => self.selected = None,
        }
    }

    /// The file's own recipe for the column comes first, then recipes for the same column
    /// elsewhere; a recipe the column was already split with is chosen.
    pub fn select(&mut self, column: &str) {
        let workspace = &self.opened.workspace;
        let recorded = self
            .columns
            .iter()
            .find(|known| known.name == column)
            .and_then(FileColumn::recipe_name)
            .map(|recipe| workspace.resolve_project_path(recipe));
        let source = &self.opened.source;
        let own = RecipeCheck::of(self.opened.workspace.own_recipe_path(source, column));
        let mut recipes = vec![own];
        for stored in self.shelf.for_column(column) {
            if recipes.iter().all(|check| check.path != stored.path) {
                recipes.push(RecipeCheck {
                    path: stored.path.clone(),
                    status: RecipeStatus::Existing(Box::new(stored.recipe.clone())),
                });
            }
        }
        self.selected = Some(column.to_string());
        self.recipes = recipes;
        self.recipe = 0;
        if let Some(recorded) = recorded {
            self.choose_recipe(recorded);
        }
    }

    pub fn recipes(&self) -> &[RecipeCheck] {
        &self.recipes
    }

    pub fn recipe(&self) -> Option<&RecipeCheck> {
        self.recipes.get(self.recipe)
    }

    pub fn recipe_index(&self) -> usize {
        self.recipe
    }

    pub fn choose_recipe_option(&mut self, index: usize) {
        if index < self.recipes.len() {
            self.recipe = index;
        }
    }

    /// An existing recipe brings its own column along.
    pub fn choose_recipe(&mut self, path: PathBuf) {
        let check = RecipeCheck::of(path);
        if let Some(recipe) = check.existing()
            && self.selected.as_deref() != Some(recipe.input.column.as_str())
        {
            let column = recipe.input.column.clone();
            self.select(&column);
        }
        self.recipe = match self
            .recipes
            .iter()
            .position(|known| known.path == check.path)
        {
            Some(index) => index,
            None => {
                self.recipes.push(check);
                self.recipes.len() - 1
            }
        };
    }

    /// The recipes of the columns that are done, which together write the split file.
    pub fn finished_recipes(&self) -> anyhow::Result<Vec<Recipe>> {
        self.columns_in_header_order(ColumnState::Split)
            .map(|column| {
                let path = self.recipe_path(column);
                Recipe::load(&path).with_context(|| path.display().to_string())
            })
            .collect()
    }

    /// Columns started but not finished, which the split file leaves as they are.
    pub fn unfinished_columns(&self) -> Vec<String> {
        self.columns_in_header_order(ColumnState::InProgress)
            .map(|column| column.name.clone())
            .collect()
    }

    pub fn has_finished_split(&self) -> bool {
        self.columns_in_header_order(ColumnState::Split)
            .next()
            .is_some()
    }

    fn columns_in_header_order(&self, state: ColumnState) -> impl Iterator<Item = &FileColumn> {
        self.columns
            .iter()
            .filter(move |column| column.state() == state)
    }

    fn recipe_path(&self, column: &FileColumn) -> PathBuf {
        let workspace = &self.opened.workspace;
        match column.recipe_name() {
            Some(recipe) => workspace.resolve_project_path(recipe),
            None => workspace.own_recipe_path(&self.opened.source, &column.name),
        }
    }

    pub fn can_split(&self) -> bool {
        self.selected.is_some()
            && self.recipe().is_some_and(|check| {
                matches!(check.status, RecipeStatus::New | RecipeStatus::Existing(_))
            })
    }

    pub fn start_session(&self) -> anyhow::Result<(ReviewSession, PathBuf)> {
        let column = self.selected.as_deref().context(messages::CHOOSE_COLUMN)?;
        let check = self.recipe().context(messages::CHOOSE_RECIPE)?;
        let recipe = match &check.status {
            RecipeStatus::Existing(recipe) => recipe.as_ref().clone(),
            RecipeStatus::New => {
                self.opened.source.column_index(column)?;
                let input = InputSettings::new(
                    column,
                    self.key_column.clone(),
                    self.opened.source.dialect(),
                );
                Recipe::new(&check.name(), input)
            }
            RecipeStatus::Unreadable(error) => anyhow::bail!("{error}"),
        };
        let session = self
            .opened
            .workspace
            .start_review(&self.opened.source, recipe)?;
        Ok((session, check.path.clone()))
    }

    pub fn keep(&mut self, column: &str) -> anyhow::Result<()> {
        self.decide(column, Some(ColumnVerdict::Keep))
    }

    /// Keeps every column that looks fine; returns how many.
    pub fn keep_all_fine(&mut self) -> anyhow::Result<usize> {
        let fine: Vec<String> = self
            .columns_in(ColumnState::LooksFine)
            .into_iter()
            .map(|column| column.name.clone())
            .collect();
        for column in &fine {
            self.keep(column)?;
        }
        Ok(fine.len())
    }

    pub fn reopen(&mut self, column: &str) -> anyhow::Result<()> {
        self.decide(column, None)
    }

    /// Records a review of the column with this recipe, finished or to be continued; a column
    /// that was done stays done.
    pub fn reviewed(&mut self, column: &str, recipe_path: &Path, done: bool) -> anyhow::Result<()> {
        let was_done = self
            .columns
            .iter()
            .any(|known| known.name == column && known.state() == ColumnState::Split);
        let workspace = &self.opened.workspace;
        let recipe = workspace.project_path(recipe_path);
        let progress = workspace.column_progress(&self.opened.source, column);
        if let Some(reviewed) = self.columns.iter_mut().find(|known| known.name == column) {
            reviewed.progress = progress;
        }
        self.shelf = workspace.recipe_shelf();
        let done = done || was_done;
        self.decide(column, Some(ColumnVerdict::Split { recipe, done }))
    }

    fn decide(&mut self, column: &str, verdict: Option<ColumnVerdict>) -> anyhow::Result<()> {
        let Some(decided) = self.columns.iter_mut().find(|known| known.name == column) else {
            anyhow::bail!("{} '{column}'", messages::UNKNOWN_COLUMN);
        };
        decided.verdict = verdict.clone();
        self.checklist
            .set_verdict(&self.file_key, column, verdict.clone());
        let workspace = &self.opened.workspace;
        workspace.save_checklist(&self.checklist)?;
        let log = match &mut self.log {
            Some(log) => log,
            None => self.log.insert(workspace.checks_log()?),
        };
        let input = SessionInput::describe(&self.opened.source, self.opened.profile.rows);
        log.column_checked(&input, column, verdict.as_ref())?;
        Ok(())
    }
}
