use crate::apply::{ApplyJob, ApplyOptions, PlanReport};
use crate::checklist::Checklist;
use crate::csv_source::{ColumnSample, CsvSource};
use crate::decision_log::DecisionLog;
use crate::error::{Result, SplitterError};
use crate::evaluation::{EvaluationReport, GoldStandard};
use crate::project::{Project, ProjectConfig};
use crate::reading::{ColumnFingerprints, ReadingChange, ReadingSettings};
use crate::reading_findings::{CharacterInventory, ReadingFinding};
use crate::recipe::Recipe;
use crate::replacing_file::ReplacingFile;
use crate::session::{ReviewSession, SessionInput};
use crate::split::CompiledRecipe;
use crate::suggestion::PreparedStep;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Workspace {
    project: Option<Project>,
    directory: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnProgress {
    Open,
    Started,
    Finished,
}

pub struct StoredRecipe {
    pub path: PathBuf,
    pub recipe: Recipe,
}

impl StoredRecipe {
    pub fn name(&self) -> String {
        self.path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// The readable recipes in the folder where a workspace keeps them.
pub struct RecipeShelf {
    recipes: Vec<StoredRecipe>,
}

impl RecipeShelf {
    fn read(directory: &Path) -> Self {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == Project::RECIPE_EXTENSION)
            })
            .collect();
        paths.sort();
        let recipes = paths
            .into_iter()
            .filter_map(|path| {
                let recipe = Recipe::load(&path).ok()?;
                Some(StoredRecipe { path, recipe })
            })
            .collect();
        Self { recipes }
    }

    pub fn for_column<'a>(&'a self, column: &'a str) -> impl Iterator<Item = &'a StoredRecipe> {
        self.recipes
            .iter()
            .filter(move |stored| stored.recipe.input.column == column)
    }
}

/// What a recipe file name holds for the column looking for its own recipe.
enum RecipeSlot {
    Free,
    Own,
    Taken,
}

impl RecipeSlot {
    fn at(path: &Path, column: &str) -> Self {
        if !path.exists() {
            return Self::Free;
        }
        match Recipe::load(path) {
            Ok(recipe) if recipe.input.column == column => Self::Own,
            _ => Self::Taken,
        }
    }
}

impl Workspace {
    const OUT_DIR: &'static str = "out";
    const CSV_EXTENSION: &'static str = "csv";
    const REPORT_EXTENSION: &'static str = "report.json";
    const NAME_SEPARATOR: char = '_';
    const PLAN_SUFFIX: &'static str = "_split";
    const NAMED_CANDIDATES: usize = 2;
    const FIRST_NUMBER: usize = 2;

    /// The project the directory is in, if any; a project file that cannot be read is an error,
    /// not a directory without a project.
    pub fn locate(directory: &Path) -> Result<Self> {
        let project = match Project::discover(directory) {
            Ok(project) => Some(project),
            Err(SplitterError::ProjectNotFound) => None,
            Err(error) => return Err(error),
        };
        Ok(Self {
            project,
            directory: directory.to_path_buf(),
        })
    }

    pub fn of_project(project: Project) -> Self {
        Self {
            directory: project.root().to_path_buf(),
            project: Some(project),
        }
    }

    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    pub fn config(&self) -> ProjectConfig {
        self.project
            .as_ref()
            .map(|project| project.config().clone())
            .unwrap_or_else(|| ProjectConfig::named(""))
    }

    pub fn base_dir(&self) -> &Path {
        self.project
            .as_ref()
            .map_or(self.directory.as_path(), Project::root)
    }

    pub fn out_dir(&self) -> PathBuf {
        self.project
            .as_ref()
            .map_or_else(|| self.directory.join(Self::OUT_DIR), Project::out_dir)
    }

    pub fn recipes_dir(&self) -> PathBuf {
        self.project
            .as_ref()
            .map_or_else(|| self.directory.clone(), Project::recipes_dir)
    }

    pub fn recipe_path(&self, name: &str) -> PathBuf {
        self.recipes_dir()
            .join(name)
            .with_extension(Project::RECIPE_EXTENSION)
    }

    pub fn recipe_shelf(&self) -> RecipeShelf {
        RecipeShelf::read(&self.recipes_dir())
    }

    /// The recipe for splitting this column of this file: named after the file, else after the
    /// file and the column, else numbered; never a name that holds a recipe for another column.
    pub fn own_recipe_path(&self, source: &CsvSource, column: &str) -> PathBuf {
        let mut first_free = None;
        for (place, path) in self.recipe_candidates(source, column).enumerate() {
            match RecipeSlot::at(&path, column) {
                RecipeSlot::Own => return path,
                RecipeSlot::Free if place + 1 >= Self::NAMED_CANDIDATES => {
                    return first_free.unwrap_or(path);
                }
                RecipeSlot::Free => {
                    first_free.get_or_insert(path);
                }
                RecipeSlot::Taken => {}
            }
        }
        unreachable!("the numbered recipe names never run out")
    }

    fn recipe_candidates(&self, source: &CsvSource, column: &str) -> impl Iterator<Item = PathBuf> {
        let stem = source.file_stem();
        let column_name: String = column
            .chars()
            .map(|character| {
                if character.is_alphanumeric() {
                    character
                } else {
                    Self::NAME_SEPARATOR
                }
            })
            .collect();
        let with_column = format!("{stem}{}{column_name}", Self::NAME_SEPARATOR);
        let numbered_base = with_column.clone();
        let numbered = (Self::FIRST_NUMBER..)
            .map(move |number| format!("{numbered_base}{}{number}", Self::NAME_SEPARATOR));
        [stem, with_column]
            .into_iter()
            .chain(numbered)
            .map(|name| self.recipe_path(&name))
    }

    /// How far the own recipe for this column of this file has come.
    pub fn column_progress(&self, source: &CsvSource, column: &str) -> ColumnProgress {
        match Recipe::load(&self.own_recipe_path(source, column)) {
            Ok(recipe) if recipe.has_named_residual() => ColumnProgress::Finished,
            Ok(_) => ColumnProgress::Started,
            Err(_) => ColumnProgress::Open,
        }
    }

    /// The verdicts for the columns of the project's files; without a project nothing is kept.
    pub fn checklist(&self) -> Result<Checklist> {
        match &self.project {
            Some(project) => Checklist::load(&project.checklist_path()),
            None => Ok(Checklist::default()),
        }
    }

    pub fn save_checklist(&self, checklist: &Checklist) -> Result<()> {
        match &self.project {
            Some(project) => checklist.save(&project.checklist_path()),
            None => Ok(()),
        }
    }

    pub fn checks_log(&self) -> Result<DecisionLog> {
        let settings = self.config().log;
        match &self.project {
            Some(project) => DecisionLog::of_checks(&project.log_dir(), &settings),
            None => Ok(DecisionLog::discarding_checks(&settings)),
        }
    }

    /// How a path is written in project files: relative to the project, with forward slashes.
    pub fn project_path(&self, path: &Path) -> String {
        let path = Self::absolute(path);
        let relative = path
            .strip_prefix(Self::absolute(self.base_dir()))
            .unwrap_or(&path)
            .to_path_buf();
        relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// The path with links resolved; a file not written yet is placed in its resolved folder, so
    /// that it compares with the project's root also where temporary folders are links.
    fn absolute(path: &Path) -> PathBuf {
        if let Ok(resolved) = path.canonicalize() {
            return resolved;
        }
        match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => {
                Self::absolute(parent).join(name)
            }
            _ => path.to_path_buf(),
        }
    }

    /// The path a project file names, as written by `project_path`.
    pub fn resolve_project_path(&self, path: &str) -> PathBuf {
        self.base_dir().join(path)
    }

    /// How the file is read: as the project's checklist says for it or its folder, else the
    /// default reading.
    pub fn reading_of(&self, path: &Path) -> Result<ReadingSettings> {
        Ok(self.checklist()?.reading_for(&self.project_path(path)))
    }

    /// How a file is read for these recipes: as the project keeps it, or outside a project as
    /// the first recipe that remembers a reading read its file.
    pub fn reading_for_recipes(&self, path: &Path, recipes: &[Recipe]) -> Result<ReadingSettings> {
        if self.project.is_some() {
            return self.reading_of(path);
        }
        let remembered = recipes
            .iter()
            .find_map(|recipe| recipe.input.reading.clone());
        Ok(remembered.unwrap_or_default())
    }

    pub fn open_csv(&self, path: &Path, reading: &ReadingSettings) -> Result<CsvSource> {
        let preferred = self.config().locale.preferred_delimiter();
        CsvSource::open(path, preferred, reading)
    }

    /// Keeps how the file was read in the project's checklist and logs it; without a project
    /// nothing is kept. Columns whose values the new reading changes, or that it no longer reads,
    /// lose what was decided about them and are to be checked again.
    pub fn remember_reading(&self, path: &Path, source: &CsvSource) -> Result<ReadingChange> {
        self.keep_reading(path, source, Keeping::ForTheFile)
    }

    /// Keeps the reading confirmed in layer 1: the first in a folder becomes the folder's.
    pub fn confirm_reading(&self, path: &Path, source: &CsvSource) -> Result<ReadingChange> {
        self.keep_reading(path, source, Keeping::Confirmed)
    }

    /// Whether the project has a confirmed reading for the file or its folder.
    pub fn has_confirmed_reading(&self, path: &Path) -> Result<bool> {
        if self.project.is_none() {
            return Ok(false);
        }
        Ok(self
            .checklist()?
            .has_confirmed_reading(&self.project_path(path)))
    }

    /// Why layer 1 is shown for a file opened with the project's reading; `None` when the file
    /// passes it: its reading is confirmed, nothing breaks it and its columns are those of an
    /// accepted file, or no file is accepted yet.
    pub fn reading_doubt(&self, path: &Path, source: &CsvSource) -> Result<Option<ReadingDoubt>> {
        if !self.has_confirmed_reading(path)? {
            return Ok(Some(ReadingDoubt::NotConfirmed));
        }
        let findings = ReadingFinding::all_in(source)?;
        if findings.iter().any(|finding| finding.kind.needs_a_look()) {
            return Ok(Some(ReadingDoubt::DoesNotFit));
        }
        let checklist = self.checklist()?;
        if checklist.has_accepted_files()
            && checklist.accepted_with_columns(source.headers()).is_none()
        {
            return Ok(Some(ReadingDoubt::OtherColumns));
        }
        Ok(None)
    }

    /// The unusual characters of the file that the accepted files of its folder did not have;
    /// none where no accepted file of the folder knows its characters.
    pub fn new_characters(&self, path: &Path, source: &CsvSource) -> Result<Vec<char>> {
        if self.project.is_none() {
            return Ok(Vec::new());
        }
        let Some(seen) = self
            .checklist()?
            .characters_beside(&self.project_path(path))
        else {
            return Ok(Vec::new());
        };
        Ok(CharacterInventory::of(source)?.unusual_besides(&seen))
    }

    /// The decided columns a new reading would send back to be checked again, changing nothing.
    pub fn reading_change(&self, path: &Path, source: &CsvSource) -> Result<ReadingChange> {
        if self.project.is_none() {
            return Ok(ReadingChange::default());
        }
        let file = self.project_path(path);
        let checklist = self.checklist()?;
        let kept = checklist.reading_for(&file);
        let decided: Vec<String> = checklist
            .file(&file)
            .map(|checked| checked.columns.keys().cloned().collect())
            .unwrap_or_default();
        if decided.is_empty() || kept == *source.reading() {
            return Ok(ReadingChange::default());
        }
        let Ok(before) = self.open_csv(path, &kept) else {
            return Ok(ReadingChange::of_all(decided));
        };
        let change = ReadingChange::between(
            &ColumnFingerprints::of(&before)?,
            &ColumnFingerprints::of(source)?,
        );
        Ok(change.among(&decided))
    }

    fn keep_reading(
        &self,
        path: &Path,
        source: &CsvSource,
        keeping: Keeping,
    ) -> Result<ReadingChange> {
        if self.project.is_none() {
            return Ok(ReadingChange::default());
        }
        let file = self.project_path(path);
        let mut checklist = self.checklist()?;
        let unchanged = checklist.reading_for(&file) == *source.reading();
        let already_kept = match keeping {
            Keeping::ForTheFile => unchanged,
            Keeping::Confirmed => unchanged && checklist.has_confirmed_reading(&file),
        };
        if already_kept {
            return Ok(ReadingChange::default());
        }
        let change = self.reading_change(path, source)?;
        let reading = source.reading().clone();
        match keeping {
            Keeping::ForTheFile => checklist.set_reading(&file, reading),
            Keeping::Confirmed => checklist.confirm_reading(&file, reading),
        }
        for column in change.touched() {
            checklist.set_verdict(&file, column, None);
        }
        self.save_checklist(&checklist)?;
        self.checks_log()?
            .reading_confirmed(source, &source.changes()?, &change)?;
        Ok(change)
    }

    pub fn sample(&self, source: &CsvSource, column: &str) -> Result<(ColumnSample, usize)> {
        let values = source.column_values(column)?;
        let rows = values.len();
        let sample_size = self.config().proposals.sample_size;
        Ok((
            ColumnSample::evenly_spaced(column, values, sample_size),
            rows,
        ))
    }

    pub fn decision_log(&self, recipe: &Recipe) -> Result<DecisionLog> {
        let settings = self.config().log;
        match &self.project {
            Some(project) => DecisionLog::in_directory(&project.log_dir(), &settings, &recipe.id),
            None => Ok(DecisionLog::discarding(&settings, &recipe.id)),
        }
    }

    /// Starts the review of a recipe's column; the recipe remembers how the file was read.
    pub fn start_review(
        &self,
        source: &CsvSource,
        mut recipe: Recipe,
        prepared: &[PreparedStep],
    ) -> Result<ReviewSession> {
        recipe.input.remember_reading(source.reading());
        let values = source.column_values(&recipe.input.column)?;
        let rows = values.len();
        let wanted_rows: Vec<usize> = prepared
            .iter()
            .flat_map(|step| step.rows.iter().copied())
            .collect();
        let sample = ColumnSample::evenly_spaced_including(
            &recipe.input.column,
            values,
            self.config().proposals.sample_size,
            &wanted_rows,
        );
        let log = self.decision_log(&recipe)?;
        ReviewSession::start(
            &sample,
            SessionInput::describe(source, rows),
            recipe,
            &self.config(),
            self.base_dir(),
            log,
            prepared,
        )
    }

    /// How the window writes output: with a byte order mark where the locale's Excel needs one.
    pub fn apply_options(&self) -> ApplyOptions {
        let config = self.config();
        ApplyOptions {
            status_column: false,
            byte_order_mark: config.locale.writes_byte_order_mark(),
            drift_tolerance: config.apply.drift_tolerance,
        }
    }

    /// The output file: named after the recipe, or after the input file when several recipes
    /// split it. A project's output folder holds the outputs of many inputs, so there the name
    /// carries the input's short fingerprint; outside a project the output goes next to where
    /// the work happens and gets the fingerprint only when another input's output has the name.
    pub fn default_output(&self, recipes: &[Recipe], source: &CsvSource) -> PathBuf {
        match recipes {
            [only] => self.output_named(&only.name, source),
            _ => self.file_output(source),
        }
    }

    /// The output of a whole file, split by the recipes of its columns: named after the file.
    pub fn file_output(&self, source: &CsvSource) -> PathBuf {
        self.output_named(
            &format!("{}{}", source.file_stem(), Self::PLAN_SUFFIX),
            source,
        )
    }

    fn output_named(&self, name: &str, source: &CsvSource) -> PathBuf {
        let csv_file = |stem: &str| format!("{stem}.{}", Self::CSV_EXTENSION);
        let with_fingerprint = csv_file(&format!(
            "{name}{}{}",
            Self::NAME_SEPARATOR,
            source.fingerprint().short()
        ));
        if self.project.is_some() {
            return self.out_dir().join(with_fingerprint);
        }
        let plain = self.directory.join(csv_file(name));
        if Self::holds_output_of_another_input(&plain, source) {
            self.directory.join(with_fingerprint)
        } else {
            plain
        }
    }

    /// An output file is another input's when it exists and its report does not name this input.
    fn holds_output_of_another_input(output: &Path, source: &CsvSource) -> bool {
        output.exists()
            && PlanReport::input_of(&Self::report_path(output)).as_deref()
                != Some(source.fingerprint().as_str())
    }

    pub fn report_path(output: &Path) -> PathBuf {
        output.with_extension(Self::REPORT_EXTENSION)
    }

    /// Splits the file with one recipe per column into one output file, with a report next to it.
    pub fn apply(
        &self,
        recipes: &[Recipe],
        source: &CsvSource,
        output: &Path,
        options: &ApplyOptions,
    ) -> Result<PlanReport> {
        if source.is_read_from(output) {
            return Err(SplitterError::OutputIsInput(output.to_path_buf()));
        }
        let compiled = self.compile(recipes)?;
        let job = ApplyJob::for_plan(recipes.iter().zip(&compiled).collect(), source)?;
        if let Some(directory) = output.parent() {
            std::fs::create_dir_all(directory)
                .map_err(|error| SplitterError::io(directory, error))?;
        }
        let mut split_file = ReplacingFile::create(output)?;
        let report = job.run(&mut split_file, options)?;
        report.save(&Self::report_path(output))?;
        split_file.replace()?;
        Ok(report)
    }

    /// Runs the recipes over the whole file without writing anything, to see how they would do.
    pub fn dry_run(&self, recipes: &[Recipe], source: &CsvSource) -> Result<PlanReport> {
        let compiled = self.compile(recipes)?;
        let job = ApplyJob::for_plan(recipes.iter().zip(&compiled).collect(), source)?;
        job.run(std::io::sink(), &self.apply_options())
    }

    fn compile(&self, recipes: &[Recipe]) -> Result<Vec<CompiledRecipe>> {
        recipes
            .iter()
            .map(|recipe| recipe.compile(self.base_dir()))
            .collect()
    }

    pub fn evaluate(&self, recipe: &Recipe, gold: &CsvSource) -> Result<EvaluationReport> {
        let compiled = recipe.compile(self.base_dir())?;
        let gold = GoldStandard::read(gold, recipe)?;
        Ok(gold.evaluate(recipe, &compiled))
    }
}

/// How a reading is kept: for the file alone, or as confirmed in layer 1, where the first
/// reading of a folder becomes the folder's.
/// Why layer 1 stops at a file instead of passing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadingDoubt {
    /// Neither the file nor its folder has a reading confirmed in layer 1.
    NotConfirmed,
    /// Something breaks the reading in this file: see what looks off.
    DoesNotFit,
    /// No accepted file has these columns.
    OtherColumns,
}

#[derive(Clone, Copy)]
enum Keeping {
    ForTheFile,
    Confirmed,
}
