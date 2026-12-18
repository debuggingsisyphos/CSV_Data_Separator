use console::Term;
use std::io::{BufRead, IsTerminal, StdinLock};

pub enum Terminal {
    Interactive(Term),
    Scripted(StdinLock<'static>),
}

impl Terminal {
    const END_OF_SCRIPT_KEY: char = 'q';

    pub fn detect() -> Self {
        let term = Term::stdout();
        if term.is_term() && std::io::stdin().is_terminal() {
            Self::Interactive(term)
        } else {
            Self::Scripted(std::io::stdin().lock())
        }
    }

    pub fn is_interactive(&self) -> bool {
        matches!(self, Self::Interactive(_))
    }

    pub fn clear(&self) -> std::io::Result<()> {
        match self {
            Self::Interactive(term) => term.clear_screen(),
            Self::Scripted(_) => Ok(()),
        }
    }

    pub fn key(&mut self) -> std::io::Result<char> {
        match self {
            Self::Interactive(term) => term.read_char(),
            Self::Scripted(input) => Ok(Self::next_line(input)?
                .and_then(|line| line.trim().chars().next())
                .unwrap_or(Self::END_OF_SCRIPT_KEY)),
        }
    }

    pub fn line(&mut self, prompt: &str) -> std::io::Result<String> {
        self.line_with_default(prompt, "")
    }

    pub fn line_with_default(&mut self, prompt: &str, initial: &str) -> std::io::Result<String> {
        print!("{prompt} ");
        match self {
            Self::Interactive(term) => {
                std::io::Write::flush(&mut std::io::stdout())?;
                term.read_line_initial_text(initial)
            }
            Self::Scripted(input) => {
                let answered = Self::next_line(input)?.unwrap_or_default();
                let line = if answered.is_empty() {
                    initial.to_owned()
                } else {
                    answered
                };
                println!("{line}");
                Ok(line)
            }
        }
    }

    pub fn confirm(&mut self, prompt: &str) -> std::io::Result<bool> {
        const YES: [&str; 3] = ["y", "yes", "j"];
        let answer = self.line(prompt)?;
        Ok(YES.contains(&answer.trim().to_lowercase().as_str()))
    }

    pub fn wait_for_key(&mut self, prompt: &str) -> std::io::Result<()> {
        if self.is_interactive() {
            println!("{prompt}");
            self.key()?;
        }
        Ok(())
    }

    fn next_line(input: &mut StdinLock<'static>) -> std::io::Result<Option<String>> {
        let mut line = String::new();
        let read = input.read_line(&mut line)?;
        Ok((read > 0).then(|| line.trim_end_matches(['\r', '\n']).to_string()))
    }
}
