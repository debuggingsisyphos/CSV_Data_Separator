use crate::render::{ApplySummary, InspectView};
use anyhow::Context;
use clap::{Args, Parser, Subcommand};
use splitter_core::project::{Project, ProjectConfig};
use splitter_core::{ApplyJob, ApplyOptions, CsvSource, DialectOverrides, Recipe, TextEncoding};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const INSPECT_SAMPLE_SIZE: usize = 10;

#[derive(Parser)]
#[command(name = "splitter", version, about = crate::messages::ABOUT)]
pub struct Cli {
    #[command(subcommand)]
    command: Command,
    #[command(flatten)]
    dialect: DialectArgs,
}

#[derive(Args)]
struct DialectArgs {
    #[arg(long, global = true, value_parser = parse_delimiter, help = crate::messages::HELP_DELIMITER)]
    delimiter: Option<u8>,
    #[arg(long, global = true, help = crate::messages::HELP_ENCODING)]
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
    #[command(about = crate::messages::ABOUT_INSPECT)]
    Inspect(InspectCommand),
    #[command(about = crate::messages::ABOUT_APPLY)]
    Apply(ApplyCommand),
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
            Command::Inspect(command) => command.run(&self.dialect),
            Command::Apply(command) => command.run(&self.dialect),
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
            .with_context(|| format!("{} {}", crate::messages::READING, path.display()))
    }
}

fn parse_delimiter(text: &str) -> Result<u8, String> {
    match text {
        "\\t" | "tab" => Ok(b'\t'),
        single if single.len() == 1 && single.is_ascii() => Ok(single.as_bytes()[0]),
        _ => Err(crate::messages::INVALID_DELIMITER.to_string()),
    }
}

#[derive(Args)]
struct InspectCommand {
    csv: PathBuf,
    #[arg(long)]
    column: Option<String>,
}

impl InspectCommand {
    fn run(&self, dialect: &DialectArgs) -> anyhow::Result<Outcome> {
        let source = Workspace::locate()?.open_csv(&self.csv, dialect)?;
        let profile = source.profile()?;
        let sample = match &self.column {
            Some(column) => Some(source.sample(column, INSPECT_SAMPLE_SIZE)?),
            None => None,
        };
        print!(
            "{}",
            InspectView {
                source: &source,
                profile: &profile,
                sample: sample.as_ref(),
            }
        );
        Ok(Outcome::Success)
    }
}

#[derive(Args)]
struct ApplyCommand {
    csv: PathBuf,
    #[arg(long)]
    recipe: PathBuf,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long, help = crate::messages::HELP_STRICT)]
    strict: bool,
    #[arg(long, help = crate::messages::HELP_BOM)]
    bom: bool,
    #[arg(long, help = crate::messages::HELP_STATUS_COLUMN)]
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
