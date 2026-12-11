use crate::render::InspectView;
use clap::{Args, Parser, Subcommand};
use splitter_core::{CsvSource, DialectOverrides, Locale, TextEncoding};
use std::path::PathBuf;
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
}

pub enum Outcome {
    Success,
    Failure,
}

impl Outcome {
    const SUCCESS_CODE: u8 = 0;
    const FAILURE_CODE: u8 = 1;

    pub fn exit_code(&self) -> ExitCode {
        ExitCode::from(match self {
            Self::Success => Self::SUCCESS_CODE,
            Self::Failure => Self::FAILURE_CODE,
        })
    }
}

impl Cli {
    pub fn run(&self) -> anyhow::Result<Outcome> {
        match &self.command {
            Command::Inspect(command) => command.run(&self.dialect),
        }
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
        let locale = Locale::default();
        let source = CsvSource::open(&self.csv, locale.preferred_delimiter(), dialect.overrides())?;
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
