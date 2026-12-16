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
    AnalyzedSample, ApplyOptions, ColumnSample, CsvFolder, CsvSource, DialectOverrides,
    EvaluationReport, FileCheck, FilePlan, FileState, FolderFile, InputSettings, ProblemReport,
    Recipe, RowContext, SplitterError, Suggestions, TextEncoding, Tokenizer, Workspace,
};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "splitter", version, about = messages::ABOUT)]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
    #[command(flatten)]
    dialect: DialectArgs,
}

#[derive(Args)]
struct DialectArgs {
    #[arg(long, global = true, value_parser = parse_delimiter, help = messages::HELP_DELIMITER)]
    delimiter: Option<u8>,
    #[arg(long, global = true, help = messages::HELP_ENCODING)]
    encoding: Option<TextEncoding>,
}

impl DialectArgs {
    fn overrides(&self) -> DialectOverrides {
        DialectOverrides {
            delimiter: self.delimiter,
            encoding: self.encoding,
        }
    }

    fn open_csv(&self, workspace: &Workspace, path: &Path) -> anyhow::Result<CsvSource> {
        let source = workspace
            .open_csv(path, self.overrides())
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
            Command::Inspect(command) => command.run(&self.dialect),
            Command::Profile(command) => command.run(&self.dialect),
            Command::Review(command) => command.run(&self.dialect),
            Command::Apply(command) => command.run(&self.dialect),
            Command::Test(command) => command.run(&self.dialect),
            Command::Check(command) => command.run(&self.dialect),
        }
    }
}

fn current_workspace() -> anyhow::Result<Workspace> {
    Ok(Workspace::locate(&std::env::current_dir()?))
}

fn project_folder(directory: &Path) -> anyhow::Result<(Workspace, CsvFolder)> {
    let workspace = Workspace::locate(directory);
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

fn parse_delimiter(text: &str) -> Result<u8, String> {
    match text {
        "\\t" | "tab" => Ok(b'\t'),
        single if single.len() == 1 && single.is_ascii() => Ok(single.as_bytes()[0]),
        _ => Err(messages::INVALID_DELIMITER.to_string()),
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

    fn run(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        let workspace = current_workspace()?;
        let source = dialect.open_csv(&workspace, &self.csv)?;
        let profile = source.profile()?;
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
    fn run(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        let workspace = current_workspace()?;
        let source = dialect.open_csv(&workspace, &self.csv)?;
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
    fn run(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        let workspace = current_workspace()?;
        let source = dialect.open_csv(&workspace, &self.csv)?;
        let recipe_path = self.recipe_path(&workspace, &source)?;
        let recipe = self.open_or_create_recipe(&recipe_path, &source)?;
        if workspace.project().is_none() {
            println!("{}", messages::NO_DECISION_LOG);
        }
        let session = workspace.start_review(&source, recipe, &[])?;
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
    fn run(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        if self.csv.is_dir() {
            return self.run_on_folder(dialect);
        }
        ensure!(!self.recipe.is_empty(), messages::RECIPE_REQUIRED);
        let workspace = current_workspace()?;
        let recipes = self
            .recipe
            .iter()
            .map(|path| Recipe::load(path))
            .collect::<Result<Vec<Recipe>, _>>()?;
        let source = dialect.open_csv(&workspace, &self.csv)?;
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
    fn run_on_folder(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        ensure!(
            self.recipe.is_empty() && self.out.is_none(),
            messages::FOLDER_APPLY_ARGUMENTS
        );
        let (workspace, folder) = project_folder(&self.csv)?;
        let lines = folder
            .files
            .iter()
            .map(|file| {
                self.apply_accepted(&workspace, file, dialect)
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
        dialect: &DialectArgs,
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
        let source = dialect.open_csv(workspace, &file.path)?;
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
    fn run(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        let (workspace, folder) = project_folder(&self.folder)?;
        let checklist = workspace.checklist()?;
        let checks = folder
            .files
            .iter()
            .map(|file| {
                file.check(&workspace, &checklist, dialect.overrides())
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
    fn run(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        let workspace = current_workspace()?;
        let recipe = Recipe::load(&self.recipe)?;
        let gold = dialect.open_csv(&workspace, &self.gold)?;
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
