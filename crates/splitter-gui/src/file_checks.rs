use crate::column_inspection::{BackgroundChecks, ColumnInspection};
use crate::language::texts;
use crate::opened_csv::{OpenedCsv, RecipeCheck, RecipeStatus, SessionReadings};
use crate::widgets::VALUE_SEPARATOR;
use anyhow::Context as _;
use splitter_core::{
    AcceptedFile, Answer, Checklist, ColumnCheck, ColumnFingerprints, ColumnProgress,
    ColumnToReview, ColumnVerdict, DecisionLog, FileColumns, FilePlan, InputSettings, NormalizeOp,
    PartKind, PreparationRule, RaggedRows, ReadingChange, ReadingSettings, Recipe, RecipeShelf,
    ReviewSession, SessionInput, SuggestedAction, SuggestedStep, Suggestion,
};
use std::path::{Path, PathBuf};

/// Where the work on a file stands; it decides how the step bar leads on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStage {
    /// No column is selected, and some are still to be kept or split.
    Choosing,
    /// The selected column is still being read.
    Reading,
    /// The selected column waits to be kept or split; `splits` when it is one to be split.
    Deciding { splits: bool },
    /// The selected column is kept or split; others are still open.
    Settled,
    /// Every column is kept or split, so the file can be accepted.
    Finished,
    /// The file is accepted as it is now.
    Accepted,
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
            Self::ToCheck => texts().column_check.to_check,
            Self::LooksFine => texts().looks_fine,
            Self::InProgress => texts().in_progress,
            Self::Split => texts().split_state,
            Self::Kept => texts().kept,
        }
    }
}

/// A column of the opened file and what is known or decided about it; its inspection arrives
/// once the column is profiled.
pub struct FileColumn {
    pub name: String,
    pub inspection: Option<ColumnInspection>,
    progress: ColumnProgress,
    pub verdict: Option<ColumnVerdict>,
    sent_back: bool,
}

impl FileColumn {
    pub fn is_being_read(&self) -> bool {
        self.inspection.is_none()
    }

    /// Whether a take-over found that the column no longer looks as it did when it was kept.
    pub fn is_sent_back(&self) -> bool {
        self.sent_back
    }

    fn needs_a_look(&self) -> bool {
        self.inspection
            .as_ref()
            .is_none_or(ColumnInspection::needs_a_look)
    }

    /// The kind of part a column of several parts has in most rows.
    pub fn packed_part(&self) -> Option<PartKind> {
        self.inspection.as_ref()?.profile().packed_part()
    }

    pub fn state(&self) -> ColumnState {
        match (&self.verdict, self.progress) {
            (Some(ColumnVerdict::Keep { .. }), _) => ColumnState::Kept,
            (Some(ColumnVerdict::Split { done: true, .. }), _) => ColumnState::Split,
            (Some(ColumnVerdict::Split { done: false, .. }), _) => ColumnState::InProgress,
            (None, ColumnProgress::Finished) => ColumnState::Split,
            (None, ColumnProgress::Started) => ColumnState::InProgress,
            (None, ColumnProgress::Open) if self.sent_back || self.needs_a_look() => {
                ColumnState::ToCheck
            }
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
    pub to_review: Vec<ColumnToReview>,
}

impl TakeOver {
    pub fn describe(&self) -> String {
        if self.to_review.is_empty() {
            format!(
                "{} {}: {}",
                texts().same_columns_as,
                self.from,
                texts().taken_over_clean
            )
        } else {
            let columns: Vec<String> = self.to_review.iter().map(Self::reason).collect();
            let columns = columns.join(VALUE_SEPARATOR);
            format!(
                "{} {}: {} {columns}",
                texts().same_columns_as,
                self.from,
                texts().taken_over_to_review
            )
        }
    }

    fn reason(review: &ColumnToReview) -> String {
        let warnings: Vec<String> = review
            .warnings
            .iter()
            .map(|warning| texts().warning(warning))
            .collect();
        format!("{} ({})", review.column, warnings.join("; "))
    }
}

/// The columns of one file worked through like a to-do list: each is kept as it is or split with
/// a recipe. Verdicts are saved in the project's checklist and logged.
pub struct FileChecks {
    pub opened: OpenedCsv,
    pub ragged: RaggedRows,
    columns: Vec<FileColumn>,
    checks: Option<BackgroundChecks>,
    file_key: String,
    checklist: Checklist,
    log: Option<DecisionLog>,
    shelf: RecipeShelf,
    selected: Option<String>,
    chosen_by_hand: bool,
    recipes: Vec<RecipeCheck>,
    recipe: usize,
}

impl FileChecks {
    /// The columns `select_next` goes on with, in this order.
    const NEXT_STATES: [ColumnState; 2] = [ColumnState::ToCheck, ColumnState::InProgress];

    pub fn new(opened: OpenedCsv) -> anyhow::Result<Self> {
        let names = opened.source.headers().to_vec();
        Self::checking(opened, names)
    }

    /// The file's columns, with these profiled on a thread of their own.
    fn checking(opened: OpenedCsv, to_profile: Vec<String>) -> anyhow::Result<Self> {
        let workspace = &opened.workspace;
        let checklist = workspace.checklist()?;
        let file_key = workspace.project_path(&opened.path);
        let columns = opened
            .source
            .headers()
            .iter()
            .map(|name| FileColumn {
                name: name.clone(),
                inspection: None,
                progress: workspace.column_progress(&opened.source, name),
                verdict: checklist.verdict(&file_key, name).cloned(),
                sent_back: false,
            })
            .collect();
        let file_columns = FileColumns::read(&opened.source)?;
        let ragged = file_columns.ragged_rows().clone();
        let checks = BackgroundChecks::start(file_columns, to_profile);
        Ok(Self {
            ragged,
            shelf: workspace.recipe_shelf(),
            columns,
            checks: Some(checks),
            file_key,
            checklist,
            log: None,
            selected: None,
            chosen_by_hand: false,
            recipes: Vec::new(),
            recipe: 0,
            opened,
        })
    }

    /// Reads the file again with these rules added to its reading.
    pub fn prepare_further(&mut self, rules: &[PreparationRule]) -> anyhow::Result<ReadingChange> {
        let reading = rules.iter().cloned().fold(
            self.opened.source.reading().clone(),
            ReadingSettings::with_rule,
        );
        self.read_again(reading)
    }

    /// Reads the file again without these rules.
    pub fn prepare_without(&mut self, rules: &[PreparationRule]) -> anyhow::Result<ReadingChange> {
        let reading = rules.iter().fold(
            self.opened.source.reading().clone(),
            ReadingSettings::without_rule,
        );
        self.read_again(reading)
    }

    /// Reads the file another way, which is kept as the file's reading (or its folder's, for
    /// the folder's first). Columns whose values stay as they were
    /// keep their verdicts and profiles; the others are profiled again and to be looked at again:
    /// a split column stays with its recipe, in progress. Returns what changed.
    fn read_again(&mut self, reading: ReadingSettings) -> anyhow::Result<ReadingChange> {
        let path = self.opened.path.clone();
        let workspace = &self.opened.workspace;
        let source = workspace.open_csv(&path, &reading)?;
        let change = ReadingChange::between(
            &ColumnFingerprints::of(&self.opened.source)?,
            &ColumnFingerprints::of(&source)?,
        );
        match workspace.project() {
            Some(_) => {
                workspace.confirm_reading(&path, &source)?;
            }
            None => SessionReadings::keep(&path, reading),
        }
        let is_changed = |name: &str| change.touched().any(|touched| touched == name);
        let to_profile = self
            .columns
            .iter()
            .filter(|column| column.is_being_read() || is_changed(&column.name))
            .map(|column| column.name.clone())
            .collect();
        let mut opened = OpenedCsv::of_source(OpenedCsv::workspace_of(&path)?, &path, source)?;
        opened.reading_change = change.clone();
        let mut checks = Self::checking(opened, to_profile)?;
        let without_project = checks.opened.workspace.project().is_none();
        let mut resumed = Vec::new();
        for column in &mut checks.columns {
            let Some(before) = self
                .columns
                .iter_mut()
                .find(|known| known.name == column.name)
            else {
                continue;
            };
            if is_changed(&column.name) {
                match before.verdict.take() {
                    Some(ColumnVerdict::Split { recipe, .. }) => {
                        resumed.push((column.name.clone(), recipe));
                    }
                    Some(ColumnVerdict::Keep { .. }) => column.sent_back = true,
                    None => {}
                }
                continue;
            }
            column.inspection = before.inspection.take();
            column.sent_back = before.sent_back;
            if without_project {
                column.verdict = before.verdict.clone();
            }
        }
        checks.selected = self.selected.take();
        checks.chosen_by_hand = self.chosen_by_hand;
        checks.recipes = std::mem::take(&mut self.recipes);
        checks.recipe = self.recipe;
        for (column, recipe) in resumed {
            checks.decide(
                &column,
                Some(ColumnVerdict::Split {
                    recipe,
                    done: false,
                }),
            )?;
        }
        *self = checks;
        Ok(change)
    }

    /// What prepared the cells when the chosen recipe was saved that the reading now leaves out.
    pub fn missing_preparation(&self) -> Vec<NormalizeOp> {
        self.recipe()
            .and_then(RecipeCheck::existing)
            .map(|recipe| {
                recipe
                    .input
                    .missing_preparation(self.opened.source.reading())
            })
            .unwrap_or_default()
    }

    pub fn columns(&self) -> &[FileColumn] {
        &self.columns
    }

    /// Columns in a given state, in the order of the file.
    pub fn columns_in(&self, state: ColumnState) -> Vec<&FileColumn> {
        self.columns
            .iter()
            .filter(|column| column.state() == state)
            .collect()
    }

    pub fn has_columns_to_check(&self) -> bool {
        self.columns.iter().any(|column| {
            matches!(
                column.state(),
                ColumnState::ToCheck | ColumnState::InProgress
            )
        })
    }

    /// Takes the profiles that arrived since; returns whether some are still being read.
    pub fn receive_checks(&mut self) -> bool {
        let Some(checks) = &self.checks else {
            return false;
        };
        let arrived = checks.arrived();
        self.take_checks(arrived);
        self.is_reading()
    }

    /// Waits until every column is profiled, where the file is small or nothing is to be shown
    /// in between.
    pub fn wait_for_checks(&mut self) {
        if let Some(checks) = self.checks.take() {
            self.take_checks(checks.wait_for_all());
        }
    }

    fn take_checks(&mut self, arrived: Vec<(String, ColumnCheck)>) {
        for (name, check) in arrived {
            if let Some(column) = self.columns.iter_mut().find(|known| known.name == name) {
                column.inspection = Some(ColumnInspection::new(check));
            }
        }
        if !self.is_reading() {
            self.checks = None;
        }
        let picked_looks_fine = self
            .selected()
            .is_some_and(|column| column.state() == ColumnState::LooksFine);
        if picked_looks_fine && !self.chosen_by_hand {
            self.select_next();
        }
    }

    fn is_reading(&self) -> bool {
        self.columns.iter().any(FileColumn::is_being_read)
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

    pub fn stage(&self) -> FileStage {
        if self.is_finished() {
            return match self.accepted() {
                Some(_) => FileStage::Accepted,
                None => FileStage::Finished,
            };
        }
        match self.selected() {
            None => FileStage::Choosing,
            Some(column) if column.state().is_settled() => FileStage::Settled,
            Some(column) if column.is_being_read() => FileStage::Reading,
            Some(column) => FileStage::Deciding {
                splits: column.packed_part().is_some() || column.state() == ColumnState::InProgress,
            },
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
        self.column(self.selected.as_deref()?)
    }

    fn column(&self, name: &str) -> Option<&FileColumn> {
        self.columns.iter().find(|column| column.name == name)
    }

    pub fn selected_inspection_mut(&mut self) -> Option<&mut ColumnInspection> {
        let selected = self.selected.as_deref()?;
        self.columns
            .iter_mut()
            .find(|column| column.name == selected)?
            .inspection
            .as_mut()
    }

    /// Selects the next column that needs a decision: text to split first, then unfinished ones.
    /// Whether another column than this one is left for `select_next` to go on with.
    pub fn has_next_column_besides(&self, column: &str) -> bool {
        Self::NEXT_STATES
            .into_iter()
            .flat_map(|state| self.columns_in(state))
            .any(|next| next.name != column)
    }

    pub fn select_next(&mut self) {
        let next = Self::NEXT_STATES.into_iter().find_map(|state| {
            self.columns_in(state)
                .first()
                .map(|column| column.name.clone())
        });
        match next {
            Some(column) => self.select(&column),
            None => self.selected = None,
        }
        self.chosen_by_hand = false;
    }

    /// Selects a column the analyst picked; it stays selected when its profile arrives.
    pub fn choose(&mut self, column: &str) {
        self.select(column);
        self.chosen_by_hand = true;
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

    /// Starts the review of the selected column.
    pub fn start_review(&mut self) -> anyhow::Result<(ReviewSession, PathBuf)> {
        let review = self.open_session()?;
        let column = review.0.recipe().input.column.clone();
        self.log_untaken(&column)?;
        Ok(review)
    }

    fn open_session(&self) -> anyhow::Result<(ReviewSession, PathBuf)> {
        let column = self.selected.as_deref().context(texts().choose_column)?;
        let check = self.recipe().context(texts().choose_recipe)?;
        let recipe = match &check.status {
            RecipeStatus::Existing(recipe) => recipe.as_ref().clone(),
            RecipeStatus::New => {
                self.opened.source.column_index(column)?;
                let input =
                    InputSettings::new(column, self.key_column(), self.opened.source.dialect());
                Recipe::new(&check.name(), input)
            }
            RecipeStatus::Unreadable(problem) => {
                anyhow::bail!("{}", texts().problems.describe(problem))
            }
        };
        Ok((self.session_with(recipe)?, check.path.clone()))
    }

    /// A review of the column a recipe reads, as the file is read now.
    pub fn session_with(&self, recipe: Recipe) -> anyhow::Result<ReviewSession> {
        let preferred_part = self
            .column(&recipe.input.column)
            .and_then(FileColumn::packed_part);
        let opened = &self.opened;
        Ok(opened
            .workspace
            .start_review(&opened.source, recipe, preferred_part)?)
    }

    /// The column that names the rows in reports, where this file has it.
    fn key_column(&self) -> Option<String> {
        let source = &self.opened.source;
        let key = source.reading().key_column.clone()?;
        source.headers().contains(&key).then_some(key)
    }

    /// Does what a suggestion for the selected column offers, at once and saved. Returns the
    /// columns a changed reading sends back to be checked again.
    pub fn take(&mut self, suggestion: &Suggestion) -> anyhow::Result<ReadingChange> {
        let column = self.selected.clone().context(texts().choose_column)?;
        let change = match texts().column_check.suggested_action(suggestion, &column) {
            SuggestedAction::Prepare(rules) => self.prepare_further(&rules)?,
            SuggestedAction::AddStep(step) => {
                self.change_steps(|session| {
                    session.add_manual(step.kind, &step.column, &step.pattern)?;
                    Ok(())
                })?;
                ReadingChange::default()
            }
        };
        self.choose(&column);
        self.log_answer(&column, suggestion, Answer::Change)?;
        Ok(change)
    }

    /// Takes a step a suggestion added out of the selected column's recipe again; a column whose
    /// recipe is then empty is open as before.
    pub fn take_back(&mut self, step: &SuggestedStep) -> anyhow::Result<()> {
        self.change_steps(|session| match step.added_to(session.recipe()).cloned() {
            Some(id) => session.remove_step(&id),
            None => Ok(()),
        })
    }

    fn change_steps(
        &mut self,
        change: impl FnOnce(&mut ReviewSession) -> splitter_core::Result<()>,
    ) -> anyhow::Result<()> {
        let (mut session, path) = self.open_session()?;
        change(&mut session)?;
        let recipe = session.recipe();
        let column = recipe.input.column.clone();
        recipe.save(&path)?;
        self.reviewed(&column, &path, false)?;
        self.choose(&column);
        Ok(())
    }

    /// Keeps the column as it is, expecting its shapes in the next files where so chosen.
    pub fn keep(&mut self, column: &str) -> anyhow::Result<()> {
        let verdict = self
            .columns
            .iter()
            .find(|known| known.name == column)
            .and_then(|known| known.inspection.as_ref())
            .map_or_else(ColumnVerdict::keep, ColumnInspection::keep_verdict);
        self.decide(column, Some(verdict))?;
        self.log_untaken(column)
    }

    /// Keeps a column from the list: the open one makes room for the next, any other leaves the
    /// open one where it is.
    pub fn tick(&mut self, column: &str) -> anyhow::Result<()> {
        self.keep(column)?;
        if self.selected.as_deref() == Some(column) {
            self.select_next();
        }
        Ok(())
    }

    /// Logs that the suggestions still shown for a decided column were left.
    fn log_untaken(&mut self, column: &str) -> anyhow::Result<()> {
        let left = self
            .column(column)
            .and_then(|known| known.inspection.as_ref())
            .map(|inspection| inspection.suggestions().shown().to_vec())
            .unwrap_or_default();
        for suggestion in left {
            self.log_answer(column, &suggestion, Answer::Leave)?;
        }
        Ok(())
    }

    fn log_answer(
        &mut self,
        column: &str,
        suggestion: &Suggestion,
        answer: Answer,
    ) -> anyhow::Result<()> {
        let input = SessionInput::describe(&self.opened.source, self.opened.profile.rows);
        Ok(self
            .log()?
            .suggestion_answered(&input, column, suggestion, answer)?)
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
        let to_review = FilePlan::of(template, workspace)?.columns_to_review(workspace, source)?;
        for (column, verdict) in verdicts {
            let needs_review = to_review.iter().any(|review| review.column == column);
            let verdict = match verdict {
                ColumnVerdict::Split { recipe, .. } => ColumnVerdict::Split {
                    done: !needs_review,
                    recipe,
                },
                ColumnVerdict::Keep { .. } if needs_review => {
                    self.send_back(&column);
                    continue;
                }
                keep => keep,
            };
            self.decide(&column, Some(verdict))?;
        }
        Ok(Some(TakeOver { from, to_review }))
    }

    fn send_back(&mut self, column: &str) {
        if let Some(sent) = self.columns.iter_mut().find(|known| known.name == column) {
            sent.sent_back = true;
        }
    }

    /// The acceptance of the file as it is now; a file changed since does not count as accepted.
    pub fn accepted(&self) -> Option<&AcceptedFile> {
        let accepted = self.checklist.file(&self.file_key)?.accepted.as_ref()?;
        (accepted.sha256 == *self.opened.source.fingerprint()).then_some(accepted)
    }

    /// Accepts the checked file: its output is written when a column is split or the reading
    /// changed the content, and the acceptance is recorded with the file's fingerprint. Returns
    /// the output written.
    pub fn accept(&mut self) -> anyhow::Result<Option<PathBuf>> {
        anyhow::ensure!(self.is_finished(), texts().check_every_column_first);
        let recipes = self.finished_recipes()?;
        let workspace = &self.opened.workspace;
        let source = &self.opened.source;
        let output = if recipes.is_empty() && !source.changes_content() {
            None
        } else {
            let output = workspace.file_output(source);
            workspace.apply(&recipes, source, &output, &workspace.apply_options())?;
            Some(output)
        };
        let output_name = output.as_deref().map(|path| workspace.project_path(path));
        let rows = self.opened.profile.rows;
        let accepted = AcceptedFile::of(source, rows, output_name.clone())?;
        self.checklist.accept(&self.file_key, accepted);
        workspace.save_checklist(&self.checklist)?;
        let input = SessionInput::describe(source, rows);
        self.log()?.file_accepted(&input, output_name.as_deref())?;
        Ok(output)
    }

    /// Puts a decided column back on the list. One with a recipe is in progress again, with its
    /// rules; that is recorded, because a finished recipe alone counts as a split column.
    pub fn reopen(&mut self, column: &str) -> anyhow::Result<()> {
        let recipe = self
            .column(column)
            .and_then(|decided| self.recipe_of(decided));
        self.decide(
            column,
            recipe.map(|recipe| ColumnVerdict::Split {
                recipe,
                done: false,
            }),
        )
    }

    /// The recipe a column was split with, or its own where that was started.
    fn recipe_of(&self, column: &FileColumn) -> Option<String> {
        if let Some(recipe) = column.recipe_name() {
            return Some(recipe.to_string());
        }
        let workspace = &self.opened.workspace;
        let own = workspace.own_recipe_path(&self.opened.source, &column.name);
        (column.progress != ColumnProgress::Open).then(|| workspace.project_path(&own))
    }

    /// Records a review of the column with this recipe, finished or to be continued; a column
    /// that was done stays done. A review in which nothing was decided leaves the column open and
    /// no recipe behind. Returns whether the recipe is kept.
    pub fn reviewed(
        &mut self,
        column: &str,
        recipe_path: &Path,
        done: bool,
    ) -> anyhow::Result<bool> {
        let was_done = self
            .column(column)
            .is_some_and(|known| known.state() == ColumnState::Split);
        let done = done || was_done;
        let is_kept = done || !Recipe::load(recipe_path).is_ok_and(|recipe| recipe.is_untouched());
        if !is_kept {
            std::fs::remove_file(recipe_path).with_context(|| recipe_path.display().to_string())?;
        }
        let workspace = &self.opened.workspace;
        let recipe = workspace.project_path(recipe_path);
        let progress = workspace.column_progress(&self.opened.source, column);
        if let Some(reviewed) = self.columns.iter_mut().find(|known| known.name == column) {
            reviewed.progress = progress;
        }
        self.shelf = workspace.recipe_shelf();
        self.decide(
            column,
            is_kept.then_some(ColumnVerdict::Split { recipe, done }),
        )?;
        Ok(is_kept)
    }

    fn decide(&mut self, column: &str, verdict: Option<ColumnVerdict>) -> anyhow::Result<()> {
        let Some(decided) = self.columns.iter_mut().find(|known| known.name == column) else {
            anyhow::bail!("{} '{column}'", texts().unknown_column);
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

#[cfg(test)]
mod tests {
    use super::*;
    use splitter_core::Rule;
    use splitter_core::project::Project;

    const DEMO: &[u8] = include_bytes!("../../../examples/demo/notebooks_de.csv");
    const TEXT_COLUMN: &str = "Bezeichnung";
    const KEY_COLUMN: &str = "Artikelnummer";

    fn demo_checks(folder: &Path) -> FileChecks {
        let path = folder.join("notebooks.csv");
        std::fs::write(&path, DEMO).unwrap();
        FileChecks::new(OpenedCsv::open(&path).unwrap()).unwrap()
    }

    #[test]
    fn the_stage_follows_the_decisions_on_the_columns() {
        let folder = tempfile::tempdir().unwrap();
        let mut checks = demo_checks(folder.path());
        assert_eq!(checks.stage(), FileStage::Choosing);
        checks.choose(TEXT_COLUMN);
        assert_eq!(checks.stage(), FileStage::Reading);
        checks.wait_for_checks();
        assert!(matches!(
            checks.stage(),
            FileStage::Deciding { splits: true }
        ));
        checks.keep(TEXT_COLUMN).unwrap();
        assert_eq!(checks.stage(), FileStage::Settled);
        checks.keep(KEY_COLUMN).unwrap();
        assert_eq!(checks.stage(), FileStage::Finished);
        checks.accept().unwrap();
        assert_eq!(checks.stage(), FileStage::Accepted);
        checks.reopen(KEY_COLUMN).unwrap();
        assert_eq!(checks.stage(), FileStage::Settled);
    }

    const PRICE: &str = "Preis";
    const PRICES: usize = 400;

    /// A project with a price list that has two placeholders and two prices of a rare shape.
    fn price_checks(folder: &Path) -> FileChecks {
        if !folder.join("preise.csv").exists() {
            let mut text = String::from("Nr;Preis\n");
            for row in 0..PRICES {
                text.push_str(&format!("{row};{},50 €\n", 10 + row % 80));
            }
            text.push_str("901;k.A.\n902;k.A.\n903;ca. 12 €\n");
            std::fs::write(folder.join("preise.csv"), text).unwrap();
            Project::init(folder).unwrap();
        }
        let mut checks =
            FileChecks::new(OpenedCsv::open(&folder.join("preise.csv")).unwrap()).unwrap();
        checks.wait_for_checks();
        checks.choose(PRICE);
        checks
    }

    fn suggestion(checks: &FileChecks, rule: Rule) -> Option<Suggestion> {
        let inspection = checks.selected()?.inspection.as_ref()?;
        let mut all = inspection.suggestions().all().iter();
        all.find(|suggestion| suggestion.rule == rule).cloned()
    }

    #[test]
    fn a_taken_preparation_is_saved_and_can_be_taken_back_after_reopening() {
        let folder = tempfile::tempdir().unwrap();
        let mut checks = price_checks(folder.path());
        let placeholders = suggestion(&checks, Rule::Placeholders).expect("k.A. is found");
        checks.take(&placeholders).unwrap();
        checks.wait_for_checks();
        assert_eq!(suggestion(&checks, Rule::Placeholders), None);
        assert_eq!(checks.selected().unwrap().name, PRICE);

        let mut reopened = price_checks(folder.path());
        assert_eq!(suggestion(&reopened, Rule::Placeholders), None);
        let reading = reopened.opened.source.reading().clone();
        let rules: Vec<_> = reading.rules_only_for(PRICE).cloned().collect();
        assert_eq!(rules.len(), 1);
        reopened.prepare_without(&rules).unwrap();
        reopened.wait_for_checks();
        let next_file = folder.path().join("naechste.csv");
        std::fs::copy(folder.path().join("preise.csv"), &next_file).unwrap();
        let next_reading = reopened.opened.workspace.reading_of(&next_file).unwrap();
        assert!(next_reading.prepare.is_empty());
        assert_eq!(
            suggestion(&reopened, Rule::Placeholders),
            Some(placeholders)
        );
    }

    #[test]
    fn a_taken_step_starts_the_recipe_and_taking_it_back_leaves_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut checks = price_checks(folder.path());
        let state = |checks: &FileChecks| checks.selected().unwrap().state();
        let before = state(&checks);
        let rare = suggestion(&checks, Rule::RareShapes).expect("a rare shape is found");
        let SuggestedAction::AddStep(step) = texts().column_check.suggested_action(&rare, PRICE)
        else {
            panic!("a rare shape gets its own column");
        };
        checks.take(&rare).unwrap();
        assert!(state(&checks) == ColumnState::InProgress);
        assert!(
            step.added_to(checks.recipe().unwrap().existing().unwrap())
                .is_some()
        );
        checks.take_back(&step).unwrap();
        assert!(state(&checks) == before);
        assert!(checks.recipe().unwrap().existing().is_none());
        assert!(!checks.recipe().unwrap().path.exists());
    }

    #[test]
    fn a_split_column_is_reopened_with_its_rules_even_when_its_leftover_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let mut checks = price_checks(folder.path());
        let rare = suggestion(&checks, Rule::RareShapes).unwrap();
        checks.take(&rare).unwrap();
        let (mut session, path) = checks.start_review().unwrap();
        session.name_residual("Rest").unwrap();
        session.recipe().save(&path).unwrap();
        checks.reviewed(PRICE, &path, true).unwrap();
        assert!(checks.selected().unwrap().state() == ColumnState::Split);

        checks.reopen(PRICE).unwrap();
        assert!(checks.selected().unwrap().state() == ColumnState::InProgress);
        let reopened = price_checks(folder.path());
        assert!(reopened.selected().unwrap().state() == ColumnState::InProgress);
        let recipe = reopened.recipe().unwrap().existing().unwrap();
        assert_eq!(recipe.steps.len(), 1);
    }

    #[test]
    fn a_tick_keeps_a_column_and_moves_on_only_from_the_open_one() {
        let folder = tempfile::tempdir().unwrap();
        let mut checks = demo_checks(folder.path());
        checks.wait_for_checks();
        checks.choose(TEXT_COLUMN);
        checks.tick(KEY_COLUMN).unwrap();
        assert!(checks.column(KEY_COLUMN).unwrap().state() == ColumnState::Kept);
        assert_eq!(checks.selected().unwrap().name, TEXT_COLUMN);

        checks.reopen(KEY_COLUMN).unwrap();
        assert!(!checks.column(KEY_COLUMN).unwrap().state().is_settled());
        assert_eq!(checks.selected().unwrap().name, TEXT_COLUMN);

        checks.tick(TEXT_COLUMN).unwrap();
        let opened = checks.selected().map(|column| column.name.as_str());
        assert_ne!(opened, Some(TEXT_COLUMN));
    }
}
