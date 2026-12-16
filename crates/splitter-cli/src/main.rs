mod commands;
mod failure;
mod messages;
mod render;
mod render_profile;
mod review;
mod review_screen;
mod terminal;

use clap::Parser;
use commands::Cli;
use failure::Failure;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.run() {
        Ok(outcome) => outcome.exit_code(),
        Err(error) => {
            eprint!("{}", Failure::new(&error));
            commands::Outcome::Failure.exit_code()
        }
    }
}
