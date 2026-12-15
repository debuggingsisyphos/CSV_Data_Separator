use crate::messages;
use crate::opened_csv::{OpenedCsv, RecipeCheck, RecipeStatus};
use crate::widgets::VALUE_SEPARATOR;
use anyhow::Context as _;
use splitter_core::{
    AcceptedFile, Checklist, ColumnProgress, ColumnVerdict, DecisionLog, InputSettings, Recipe,
    RecipeShelf, ReviewSession, SessionInput, Tokenizer,
};
use std::path::{Path, PathBuf};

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

/// The checks of an accepted file with the same columns, taken over for a new file.
pub struct TakeOver {
    pub from: String,
    pub to_review: Vec<String>,
}

impl TakeOver {
    pub fn describe(&self) -> String {
        if self.to_review.is_empty() {
            format!(
                "{} {}: {}",
                messages::SAME_COLUMNS_AS,
                self.from,
                messages::TAKEN_OVER_CLEAN
            )
        } else {
            let columns = self.to_review.join(VALUE_SEPARATOR);
            format!(
                "{} {}: {} {columns}",
                messages::SAME_COLUMNS_AS,
                self.from,
                messages::TAKEN_OVER_TO_REVIEW
            )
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

    /// A new file with the same columns as an accepted one takes over its verdicts. A dry run
    /// over the whole file checks the recipes; a column whose recipe raises warnings is left in
    /// progress, to be reviewed.
    pub fn take_over_known(&mut self) -> anyhow::Result<Option<TakeOver>> {
        if self.columns.iter().any(|column| column.verdict.is_some()) {
            return Ok(None);
        }
        let source = &self.opened.source;
        let Some((from, template)) = self.checklist.accepted_with_columns(source.headers()) else {
            return Ok(None);
        };
        let from = from.to_string();
        let verdicts = template.columns.clone();
        let workspace = &self.opened.workspace;
        let splits: Vec<(&String, PathBuf)> = verdicts
            .iter()
            .filter_map(|(column, verdict)| match verdict {
                ColumnVerdict::Split { recipe, .. } => {
                    Some((column, workspace.resolve_project_path(recipe)))
                }
                ColumnVerdict::Keep => None,
            })
            .collect();
        let recipes = splits
            .iter()
            .map(|(_, path)| Recipe::load(path).with_context(|| path.display().to_string()))
            .collect::<anyhow::Result<Vec<Recipe>>>()?;
        let report = workspace.dry_run(&recipes, source)?;
        let to_review: Vec<String> = splits
            .iter()
            .zip(&report.recipes)
            .filter(|(_, recipe_report)| recipe_report.has_warnings())
            .map(|((column, _), _)| column.to_string())
            .collect();
        for (column, verdict) in verdicts {
            let verdict = match verdict {
                ColumnVerdict::Split { recipe, .. } => ColumnVerdict::Split {
                    done: !to_review.contains(&column),
                    recipe,
                },
                keep => keep,
            };
            self.decide(&column, Some(verdict))?;
        }
        Ok(Some(TakeOver { from, to_review }))
    }

    /// The acceptance of the file as it is now; a file changed since does not count as accepted.
    pub fn accepted(&self) -> Option<&AcceptedFile> {
        let accepted = self.checklist.file(&self.file_key)?.accepted.as_ref()?;
        (accepted.sha256 == *self.opened.source.fingerprint()).then_some(accepted)
    }

    /// Accepts the checked file: its split output is written, if any column is split, and the
    /// acceptance is recorded with the file's fingerprint. Returns the output written.
    pub fn accept(&mut self) -> anyhow::Result<Option<PathBuf>> {
        anyhow::ensure!(self.is_finished(), messages::CHECK_EVERY_COLUMN_FIRST);
        let recipes = self.finished_recipes()?;
        let workspace = &self.opened.workspace;
        let source = &self.opened.source;
        let output = if recipes.is_empty() {
            None
        } else {
            let output = workspace.file_output(source);
            workspace.apply(&recipes, source, &output, &workspace.apply_options())?;
            Some(output)
        };
        let output_name = output.as_deref().map(|path| workspace.project_path(path));
        let rows = self.opened.profile.rows;
        let accepted = AcceptedFile {
            sha256: source.fingerprint().clone(),
            rows,
            output: output_name.clone(),
        };
        self.checklist.accept(&self.file_key, accepted);
        workspace.save_checklist(&self.checklist)?;
        let input = SessionInput::describe(source, rows);
        self.log()?.file_accepted(&input, output_name.as_deref())?;
        Ok(output)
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
        self.opened.workspace.save_checklist(&self.checklist)?;
        let input = SessionInput::describe(&self.opened.source, self.opened.profile.rows);
        self.log()?
            .column_checked(&input, column, verdict.as_ref())?;
        Ok(())
    }

    fn log(&mut self) -> anyhow::Result<&mut DecisionLog> {
        if self.log.is_none() {
            self.log = Some(self.opened.workspace.checks_log()?);
        }
        Ok(self.log.as_mut().expect("the log was just opened"))
    }
}
