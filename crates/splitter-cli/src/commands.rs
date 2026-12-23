use crate::messages;
use crate::render::{
    ApplySummary, ColumnDetails, EvaluationSummary, FolderApplyLine, FolderApplySummary,
    FolderCheckView, InspectView,
};
use crate::render_profile::ProfileReport;
use crate::review::ReviewLoop;
use crate::review_screen::ReviewSummary;
use crate::terminal::Terminal;
use anyhow::{Context, ensure};
use clap::{Args, Parser, Subcommand};
use splitter_core::project::Project;
use splitter_core::{
    AnalyzedSample, ApplyOptions, CharacterInventory, ColumnSample, CsvFolder, CsvSource,
    Delimiter, EvaluationReport, FileCheck, FilePlan, FileState, FolderFile, InputSettings,
    NormalizeOp, PreparationRule, ProblemReport, ReadingFinding, ReadingSettings, Recipe,
    RowContext, RowNumber, SplitterError, Suggestions, TextEncoding, Tokenizer, Workspace,
};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "splitter", version, about = messages::ABOUT)]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
    #[command(flatten)]
    reading: ReadingArgs,
}

/// How a file is read for this run, over what the project keeps for it or its folder.
#[derive(Args)]
struct ReadingArgs {
    #[arg(long, global = true, help = messages::HELP_DELIMITER)]
    delimiter: Option<Delimiter>,
    #[arg(long, global = true, help = messages::HELP_ENCODING)]
    encoding: Option<TextEncoding>,
    #[arg(long, global = true, help = messages::HELP_HEADER_ROW)]
    header_row: Option<RowNumber>,
    #[arg(long, global = true, help = messages::HELP_NO_QUOTES)]
    no_quotes: bool,
    #[arg(long, global = true, help = messages::HELP_LEAVE_OUT_EXTRA_FIELDS)]
    leave_out_extra_fields: bool,
    #[arg(long, global = true, value_parser = NormalizeOp::ready_made, help = messages::HELP_PREPARE)]
    prepare: Vec<NormalizeOp>,
}

impl ReadingArgs {
    /// The kept reading with the flags given for this run; a ready-made rule the reading
    /// already has for all columns is not added twice.
    fn applied_to(&self, kept: ReadingSettings) -> ReadingSettings {
        let flagged = ReadingSettings {
            encoding: self.encoding.or(kept.encoding),
            delimiter: self.delimiter.or(kept.delimiter),
            header_row: self.header_row.unwrap_or(kept.header_row),
            quotes_mark_fields: kept.quotes_mark_fields && !self.no_quotes,
            leave_out_rows_with_extra_fields: kept.leave_out_rows_with_extra_fields
                || self.leave_out_extra_fields,
            ..kept
        };
        self.prepare
            .iter()
            .map(|op| PreparationRule::for_all_columns(op.clone()))
            .fold(flagged, |reading, rule| {
                if reading.prepare.contains(&rule) {
                    reading
                } else {
                    reading.with_rule(rule)
                }
            })
    }

    fn open_csv(&self, workspace: &Workspace, path: &Path) -> anyhow::Result<CsvSource> {
        self.open_csv_for(workspace, path, &[])
    }

    /// Opens the file as the project keeps it, or outside a project as the recipes remember.
    fn open_csv_for(
        &self,
        workspace: &Workspace,
        path: &Path,
        recipes: &[Recipe],
    ) -> anyhow::Result<CsvSource> {
        let source = workspace
            .reading_for_recipes(path, recipes)
            .map(|kept| self.applied_to(kept))
            .and_then(|reading| workspace.open_csv(path, &reading))
            .with_context(|| format!("{} {}", messages::READING, path.display()))?;
        if let Some(problem) = source.encoding_problem() {
            eprint!("{}", ProblemReport::from(problem));
        }
        Ok(source)
    }
}

#[derive(Subcommand)]
enum Command {
    #[command(about = messages::ABOUT_INIT)]
    Init(InitCommand),
    #[command(about = messages::ABOUT_INSPECT)]
    Inspect(InspectCommand),
    #[command(about = messages::ABOUT_PROFILE)]
    Profile(ProfileCommand),
    #[command(about = messages::ABOUT_REVIEW)]
    Review(ReviewCommand),
    #[command(about = messages::ABOUT_APPLY)]
    Apply(ApplyCommand),
    #[command(about = messages::ABOUT_TEST)]
    Test(TestCommand),
    #[command(about = messages::ABOUT_CHECK)]
    Check(CheckCommand),
}

pub enum Outcome {
    Success,
    Failure,
    Warnings,
}

impl Outcome {
    const SUCCESS_CODE: u8 = 0;
    const FAILURE_CODE: u8 = 1;
    const WARNINGS_CODE: u8 = 2;

    pub fn exit_code(&self) -> ExitCode {
        ExitCode::from(match self {
            Self::Success => Self::SUCCESS_CODE,
            Self::Failure => Self::FAILURE_CODE,
            Self::Warnings => Self::WARNINGS_CODE,
        })
    }
}

impl Cli {
    pub fn run(&self) -> anyhow::Result<Outcome> {
        match &self.command {
            Command::Init(command) => command.run(),
            Command::Inspect(command) => command.run(&self.reading),
            Command::Profile(command) => command.run(&self.reading),
            Command::Review(command) => command.run(&self.reading),
            Command::Apply(command) => command.run(&self.reading),
            Command::Test(command) => command.run(&self.reading),
            Command::Check(command) => command.run(&self.reading),
        }
    }
}

fn current_workspace() -> anyhow::Result<Workspace> {
    Ok(Workspace::locate(&std::env::current_dir()?)?)
}

fn project_folder(directory: &Path) -> anyhow::Result<(Workspace, CsvFolder)> {
    let workspace = Workspace::locate(directory)?;
    if workspace.project().is_none() {
        return Err(SplitterError::ProjectNotFound).context(messages::FOLDER_NEEDS_PROJECT);
    }
    let folder = CsvFolder::read(&workspace, directory)?;
    Ok((workspace, folder))
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[derive(Args)]
struct InitCommand {
    directory: Option<PathBuf>,
}

impl InitCommand {
    const CURRENT_DIRECTORY: &'static str = ".";

    fn run(&self) -> anyhow::Result<Outcome> {
        let directory = self
            .directory
            .clone()
            .unwrap_or_else(|| PathBuf::from(Self::CURRENT_DIRECTORY));
        let project = Project::init(&directory)?;
        println!("{} {}", messages::PROJECT_CREATED, project.root().display());
        println!("{}", messages::NEXT_STEP);
        Ok(Outcome::Success)
    }
}

#[derive(Args)]
struct InspectCommand {
    csv: PathBuf,
    #[arg(long)]
    column: Option<String>,
}

impl InspectCommand {
    const SAMPLE_VALUES_SHOWN: usize = 10;

    fn run(&self, reading: &ReadingArgs) -> anyhow::Result<Outcome> {
        let workspace = current_workspace()?;
        let source = reading.open_csv(&workspace, &self.csv)?;
        let profile = source.profile()?;
        let changes = source.changes()?;
        let findings = ReadingFinding::all_in(&source)?;
        let characters = CharacterInventory::of(&source)?;
        let column_sample = match &self.column {
            Some(column) => {
                let (sample, _) = workspace.sample(&source, column)?;
                let analyzed = AnalyzedSample::analyze(&sample, &Tokenizer::default());
                let shown = ColumnSample::evenly_spaced(
                    column,
                    sample.cells().to_vec(),
                    Self::SAMPLE_VALUES_SHOWN,
                );
                Some((shown, analyzed))
            }
            None => None,
        };
        print!(
            "{}",
            InspectView {
                source: &source,
                profile: &profile,
                changes: &changes,
                findings: &findings,
                characters: &characters,
                column: column_sample
                    .as_ref()
                    .map(|(sample, analyzed)| ColumnDetails { sample, analyzed }),
            }
        );
        Ok(Outcome::Success)
    }
}

#[derive(Args)]
struct ProfileCommand {
    csv: PathBuf,
    #[arg(long, help = messages::HELP_PROFILE_COLUMN)]
    column: String,
}

impl ProfileCommand {
    fn run(&self, reading: &ReadingArgs) -> anyhow::Result<Outcome> {
        let workspace = current_workspace()?;
        let source = reading.open_csv(&workspace, &self.csv)?;
        let profile = source.column_profile(&self.column)?;
        let context = RowContext::of_source(&source, &self.column)?;
        let suggestions = Suggestions::for_column(&profile, &context);
        print!(
            "{}",
            ProfileReport {
                profile: &profile,
                suggestions: &suggestions,
            }
        );
        Ok(Outcome::Success)
    }
}

#[derive(Args)]
struct ReviewCommand {
    csv: PathBuf,
    #[arg(long, help = messages::HELP_COLUMN)]
    column: Option<String>,
    #[arg(long, help = messages::HELP_RECIPE_PATH, conflicts_with = "name")]
    recipe: Option<PathBuf>,
    #[arg(long, help = messages::HELP_RECIPE_NAME)]
    name: Option<String>,
    #[arg(long, help = messages::HELP_KEY_COLUMN)]
    key_column: Option<String>,
}

impl ReviewCommand {
    fn run(&self, reading: &ReadingArgs) -> anyhow::Result<Outcome> {
        let workspace = current_workspace()?;
        let source = reading.open_csv(&workspace, &self.csv)?;
        let recipe_path = self.recipe_path(&workspace, &source)?;
        let recipe = self.open_or_create_recipe(&recipe_path, &source)?;
        if workspace.project().is_none() {
            println!("{}", messages::NO_DECISION_LOG);
        }
        let session = workspace.start_review(&source, recipe, None)?;
        let session = ReviewLoop::new(session, Terminal::detect(), recipe_path.clone()).run()?;
        let decisions = session.decisions();
        let log_path = session.log().path().map(Path::to_path_buf);
        let recipe = session.finish()?;
        print!(
            "{}",
            ReviewSummary {
                recipe: &recipe,
                recipe_path: &recipe_path,
                decisions,
                log_path: log_path.as_deref(),
            }
        );
        Ok(Outcome::Success)
    }

    fn recipe_path(&self, workspace: &Workspace, source: &CsvSource) -> anyhow::Result<PathBuf> {
        if let Some(path) = &self.recipe {
            return Ok(path.clone());
        }
        workspace.project().context(messages::PROJECT_REQUIRED)?;
        Ok(match (&self.name, &self.column) {
            (Some(name), _) => workspace.recipe_path(name),
            (None, Some(column)) => workspace.own_recipe_path(source, column),
            (None, None) => workspace.recipe_path(&file_stem(&self.csv)),
        })
    }

    fn open_or_create_recipe(&self, path: &Path, source: &CsvSource) -> anyhow::Result<Recipe> {
        if path.exists() {
            let recipe = Recipe::load(path)?;
            if let Some(column) = &self.column {
                ensure!(
                    *column == recipe.input.column,
                    "{}: '{}'",
                    messages::OTHER_COLUMN,
                    recipe.input.column
                );
            }
            return Ok(recipe);
        }
        let column = self.column.as_deref().context(messages::COLUMN_REQUIRED)?;
        source.column_index(column)?;
        if let Some(key_column) = &self.key_column {
            source.column_index(key_column)?;
        }
        let input = InputSettings::new(column, self.key_column.clone(), source.dialect());
        Ok(Recipe::new(&file_stem(path), input))
    }
}

#[derive(Args)]
struct ApplyCommand {
    #[arg(help = messages::HELP_APPLY_INPUT)]
    csv: PathBuf,
    #[arg(long, help = messages::HELP_APPLY_RECIPE)]
    recipe: Vec<PathBuf>,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long, help = messages::HELP_STRICT)]
    strict: bool,
    #[arg(long, help = messages::HELP_BOM)]
    bom: bool,
    #[arg(long, help = messages::HELP_STATUS_COLUMN)]
    status_column: bool,
}

impl ApplyCommand {
    fn run(&self, reading: &ReadingArgs) -> anyhow::Result<Outcome> {
        if self.csv.is_dir() {
            return self.run_on_folder(reading);
        }
        ensure!(
            !self.recipe.is_empty() || self.out.is_some(),
            messages::RECIPE_REQUIRED
        );
        let workspace = current_workspace()?;
        let recipes = self
            .recipe
            .iter()
            .map(|path| Recipe::load(path))
            .collect::<Result<Vec<Recipe>, _>>()?;
        let source = reading.open_csv_for(&workspace, &self.csv, &recipes)?;
        let out_path = self
            .out
            .clone()
            .unwrap_or_else(|| workspace.default_output(&recipes, &source));
        let report = workspace.apply(&recipes, &source, &out_path, &self.options(&workspace))?;
        let report_path = Workspace::report_path(&out_path);
        print!(
            "{}",
            ApplySummary {
                report: &report,
                output: &out_path,
                report_path: &report_path,
            }
        );
        Ok(self.outcome(report.has_warnings()))
    }

    /// Writes the output of every accepted file that is unchanged since, with the recipes of its
    /// checks, to the output it was accepted with.
    fn run_on_folder(&self, reading: &ReadingArgs) -> anyhow::Result<Outcome> {
        ensure!(
            self.recipe.is_empty() && self.out.is_none(),
            messages::FOLDER_APPLY_ARGUMENTS
        );
        let (workspace, folder) = project_folder(&self.csv)?;
        let lines = folder
            .files
            .iter()
            .map(|file| {
                self.apply_accepted(&workspace, file, reading)
                    .with_context(|| format!("{} {}", messages::READING, file.path.display()))
            })
            .collect::<anyhow::Result<Vec<FolderApplyLine>>>()?;
        print!("{}", FolderApplySummary { lines: &lines });
        Ok(self.outcome(lines.iter().any(FolderApplyLine::has_warnings)))
    }

    fn apply_accepted(
        &self,
        workspace: &Workspace,
        file: &FolderFile,
        reading: &ReadingArgs,
    ) -> anyhow::Result<FolderApplyLine> {
        let name = file.name();
        let accepted = file
            .checked
            .as_ref()
            .filter(|_| file.state == FileState::Accepted)
            .and_then(|checked| Some((checked, checked.accepted.as_ref()?)));
        let Some((checked, accepted)) = accepted else {
            let state = file.state;
            return Ok(FolderApplyLine::NotAccepted { name, state });
        };
        let Some(output) = &accepted.output else {
            return Ok(FolderApplyLine::NothingToWrite { name });
        };
        let source = reading.open_csv(workspace, &file.path)?;
        let plan = FilePlan::of(checked, workspace)?;
        let output = workspace.resolve_project_path(output);
        let report = workspace.apply(&plan.recipes, &source, &output, &self.options(workspace))?;
        let warnings = report
            .recipes
            .iter()
            .map(|recipe| recipe.warnings.len())
            .sum();
        Ok(FolderApplyLine::Written {
            name,
            output,
            rows: report.rows,
            warnings,
        })
    }

    fn options(&self, workspace: &Workspace) -> ApplyOptions {
        ApplyOptions {
            status_column: self.status_column,
            byte_order_mark: self.bom,
            ..workspace.apply_options()
        }
    }

    fn outcome(&self, has_warnings: bool) -> Outcome {
        if self.strict && has_warnings {
            Outcome::Warnings
        } else {
            Outcome::Success
        }
    }
}

#[derive(Args)]
struct CheckCommand {
    #[arg(help = messages::HELP_FOLDER)]
    folder: PathBuf,
}

impl CheckCommand {
    fn run(&self, reading: &ReadingArgs) -> anyhow::Result<Outcome> {
        let (workspace, folder) = project_folder(&self.folder)?;
        let checklist = workspace.checklist()?;
        let checks = folder
            .files
            .iter()
            .map(|file| {
                let file_reading = reading.applied_to(checklist.reading_for(&file.key));
                file.check(&workspace, &checklist, &file_reading)
                    .with_context(|| format!("{} {}", messages::READING, file.path.display()))
            })
            .collect::<anyhow::Result<Vec<FileCheck>>>()?;
        print!(
            "{}",
            FolderCheckView {
                folder: &folder,
                checks: &checks,
            }
        );
        Ok(if checks.iter().any(FileCheck::is_open) {
            Outcome::Failure
        } else {
            Outcome::Success
        })
    }
}

#[derive(Args)]
struct TestCommand {
    #[arg(long)]
    recipe: PathBuf,
    #[arg(long, help = messages::HELP_GOLD)]
    gold: PathBuf,
    #[arg(long, default_value_t = EvaluationReport::DEFAULT_MIN_ROW_ACCURACY, help = messages::HELP_MIN_ROW_ACCURACY)]
    min_row_accuracy: f64,
}

impl TestCommand {
    fn run(&self, reading: &ReadingArgs) -> anyhow::Result<Outcome> {
        let workspace = current_workspace()?;
        let recipe = Recipe::load(&self.recipe)?;
        let gold = reading.open_csv(&workspace, &self.gold)?;
        let report = workspace.evaluate(&recipe, &gold)?;
        print!(
            "{}",
            EvaluationSummary {
                report: &report,
                min_row_accuracy: self.min_row_accuracy,
            }
        );
        Ok(if report.meets(self.min_row_accuracy) {
            Outcome::Success
        } else {
            Outcome::Failure
        })
    }
}
