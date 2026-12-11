mod commands;
mod messages;
mod render;

use clap::Parser;
use commands::Cli;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.run() {
        Ok(outcome) => outcome.exit_code(),
        Err(error) => {
            eprintln!("{} {error:#}", messages::ERROR_PREFIX);
            commands::Outcome::Failure.exit_code()
        }
    }
}
