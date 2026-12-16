use crate::messages;
use console::style;
use splitter_core::{Problem, SplitterError};
use std::fmt;

/// A failed command, printed the way rustc prints errors: what, where, why and what to do.
pub struct Failure<'a> {
    error: &'a anyhow::Error,
}

impl<'a> Failure<'a> {
    pub fn new(error: &'a anyhow::Error) -> Self {
        Self { error }
    }

    fn problem(&self) -> Option<Problem> {
        self.error
            .chain()
            .find_map(|cause| cause.downcast_ref::<SplitterError>())
            .map(SplitterError::problem)
    }

    /// What the command was doing when the problem came up, outermost first.
    fn circumstances(&self) -> impl Iterator<Item = String> {
        self.error
            .chain()
            .take_while(|cause| !cause.is::<SplitterError>())
            .map(ToString::to_string)
    }

    fn write_problem(&self, problem: &Problem, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let heading = format!("{}[{}]:", messages::ERROR, problem.kind.name());
        writeln!(
            formatter,
            "{} {}",
            style(heading).red().bold(),
            problem.summary
        )?;
        if let Some(location) = &problem.location {
            writeln!(formatter, "{} {location}", messages::LOCATION_ARROW)?;
        }
        for circumstance in self.circumstances() {
            writeln!(formatter, "{} {circumstance}", messages::NOTE)?;
        }
        if let Some(cause) = &problem.cause {
            writeln!(formatter, "{} {cause}", messages::CAUSE)?;
        }
        if !problem.fixes.is_empty() {
            let advice: Vec<&str> = problem.fixes.iter().map(|fix| fix.advice()).collect();
            writeln!(
                formatter,
                "{} {}",
                messages::HELP,
                advice.join(messages::THEN)
            )?;
        }
        Ok(())
    }
}

impl fmt::Display for Failure<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.problem() {
            Some(problem) => self.write_problem(&problem, formatter),
            None => {
                let heading = format!("{}:", messages::ERROR);
                writeln!(
                    formatter,
                    "{} {:#}",
                    style(heading).red().bold(),
                    self.error
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;
    use std::path::Path;

    #[test]
    fn core_errors_are_printed_with_kind_location_circumstance_and_help() {
        let missing = Path::new("januar.csv");
        let error = Err::<(), _>(SplitterError::io(
            missing,
            std::io::Error::from(std::io::ErrorKind::NotFound),
        ))
        .context("while reading januar.csv")
        .unwrap_err();
        let printed = Failure::new(&error).to_string();
        let lines: Vec<&str> = printed.lines().collect();
        assert_eq!(
            lines[0],
            "error[file_not_found]: the file or folder does not exist"
        );
        assert_eq!(lines[1], "  --> januar.csv");
        assert_eq!(lines[2], "  = note: while reading januar.csv");
        assert!(lines[3].starts_with("  = cause: "));
        assert!(lines[4].starts_with("  = help: check that the path is right"));
    }

    #[test]
    fn other_errors_keep_the_plain_form() {
        let error = anyhow::anyhow!("--recipe is required");
        assert_eq!(
            Failure::new(&error).to_string(),
            "error: --recipe is required\n"
        );
    }
}
