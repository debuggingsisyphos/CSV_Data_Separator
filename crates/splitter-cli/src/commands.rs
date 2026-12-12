use crate::messages;
use crate::render::{ApplySummary, ColumnDetails, EvaluationSummary, InspectView};
use crate::review::ReviewLoop;
use crate::review_screen::ReviewSummary;
use crate::terminal::Terminal;
use anyhow::{Context, ensure};
use clap::{Args, Parser, Subcommand};
use splitter_core::project::{Project, ProjectConfig};
use splitter_core::{
    AnalyzedSample, ApplyJob, ApplyOptions, ColumnSample, CsvSource, DecisionLog, DialectOverrides,
    GoldStandard, InputSettings, Recipe, ReviewSession, SessionInput, TextEncoding, Tokenizer,
};
use std::fs::File;
use std::io::BufWriter;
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
}

#[derive(Subcommand)]
enum Command {
    #[command(about = messages::ABOUT_INIT)]
    Init(InitCommand),
    #[command(about = messages::ABOUT_INSPECT)]
    Inspect(InspectCommand),
    #[command(about = messages::ABOUT_REVIEW)]
    Review(ReviewCommand),
    #[command(about = messages::ABOUT_APPLY)]
    Apply(ApplyCommand),
    #[command(about = messages::ABOUT_TEST)]
    Test(TestCommand),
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
            Command::Review(command) => command.run(&self.dialect),
            Command::Apply(command) => command.run(&self.dialect),
            Command::Test(command) => command.run(&self.dialect),
        }
    }
}

struct Workspace {
    project: Option<Project>,
    current_dir: PathBuf,
}

impl Workspace {
    fn locate() -> anyhow::Result<Self> {
        let current_dir = std::env::current_dir()?;
        let project = Project::discover(&current_dir).ok();
        Ok(Self {
            project,
            current_dir,
        })
    }

    fn config(&self) -> ProjectConfig {
        self.project
            .as_ref()
            .map(|project| project.config().clone())
            .unwrap_or_else(|| ProjectConfig::named(""))
    }

    fn base_dir(&self) -> &Path {
        self.project
            .as_ref()
            .map_or(self.current_dir.as_path(), Project::root)
    }

    fn out_dir(&self) -> PathBuf {
        self.project
            .as_ref()
            .map_or_else(|| self.current_dir.join("out"), Project::out_dir)
    }

    fn open_csv(&self, path: &Path, dialect: &DialectArgs) -> anyhow::Result<CsvSource> {
        let preferred = self.config().locale.preferred_delimiter();
        CsvSource::open(path, preferred, dialect.overrides())
            .with_context(|| format!("{} {}", messages::READING, path.display()))
    }

    fn sample(&self, source: &CsvSource, column: &str) -> anyhow::Result<(ColumnSample, usize)> {
        let values = source.column_values(column)?;
        let rows = values.len();
        let sample_size = self.config().proposals.sample_size;
        Ok((
            ColumnSample::evenly_spaced(column, values, sample_size),
            rows,
        ))
    }

    fn decision_log(&self, recipe: &Recipe) -> anyhow::Result<DecisionLog> {
        let settings = self.config().log;
        Ok(match &self.project {
            Some(project) => DecisionLog::in_directory(&project.log_dir(), &settings, &recipe.id)?,
            None => DecisionLog::discarding(&settings, &recipe.id),
        })
    }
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
        let workspace = Workspace::locate()?;
        let source = workspace.open_csv(&self.csv, dialect)?;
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
        let workspace = Workspace::locate()?;
        let config = workspace.config();
        let source = workspace.open_csv(&self.csv, dialect)?;
        let recipe_path = self.recipe_path(&workspace)?;
        let recipe = self.open_or_create_recipe(&recipe_path, &source)?;
        let (sample, rows) = workspace.sample(&source, &recipe.input.column)?;
        let log = workspace.decision_log(&recipe)?;
        if workspace.project.is_none() {
            println!("{}", messages::NO_DECISION_LOG);
        }
        let session = ReviewSession::start(
            &sample,
            SessionInput::describe(&source, rows),
            recipe,
            &config,
            workspace.base_dir(),
            log,
        )?;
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

    fn recipe_path(&self, workspace: &Workspace) -> anyhow::Result<PathBuf> {
        if let Some(path) = &self.recipe {
            return Ok(path.clone());
        }
        let project = workspace
            .project
            .as_ref()
            .context(messages::PROJECT_REQUIRED)?;
        let name = self.name.clone().unwrap_or_else(|| file_stem(&self.csv));
        Ok(project.recipe_path(&name))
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
    csv: PathBuf,
    #[arg(long)]
    recipe: PathBuf,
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
    const REPORT_EXTENSION: &'static str = "report.json";

    fn run(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        let workspace = Workspace::locate()?;
        let recipe = Recipe::load(&self.recipe)?;
        let source = workspace.open_csv(&self.csv, dialect)?;
        let compiled = recipe.compile(workspace.base_dir())?;
        let out_path = self.out.clone().unwrap_or_else(|| {
            workspace.out_dir().join(format!(
                "{}_{}.csv",
                recipe.name,
                source.fingerprint().short()
            ))
        });
        if let Some(directory) = out_path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        let options = ApplyOptions {
            status_column: self.status_column,
            byte_order_mark: self.bom,
            drift_tolerance: workspace.config().apply.drift_tolerance,
        };
        let output = BufWriter::new(File::create(&out_path)?);
        let report = ApplyJob::new(&recipe, &compiled, &source)?.run(output, &options)?;
        let report_path = out_path.with_extension(Self::REPORT_EXTENSION);
        report.save(&report_path)?;
        print!(
            "{}",
            ApplySummary {
                report: &report,
                output: &out_path,
                report_path: &report_path,
            }
        );
        Ok(if self.strict && report.has_warnings() {
            Outcome::Warnings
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
    #[arg(long, default_value_t = TestCommand::DEFAULT_MIN_ROW_ACCURACY, help = messages::HELP_MIN_ROW_ACCURACY)]
    min_row_accuracy: f64,
}

impl TestCommand {
    const DEFAULT_MIN_ROW_ACCURACY: f64 = 0.9;

    fn run(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        let workspace = Workspace::locate()?;
        let recipe = Recipe::load(&self.recipe)?;
        let compiled = recipe.compile(workspace.base_dir())?;
        let gold_source = workspace.open_csv(&self.gold, dialect)?;
        let gold = GoldStandard::read(&gold_source, &recipe)?;
        let report = gold.evaluate(&recipe, &compiled);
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
