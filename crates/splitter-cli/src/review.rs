use crate::failure::Failure;
use crate::messages;
use crate::review_screen::{PreviewTable, ReviewScreen, StatsLine, VocabularyList};
use crate::terminal::Terminal;
use console::style;
use splitter_core::{
    OnMultiple, PatternEdit, PreviewRows, ReviewSession, RuleDraft, StepId, StepKind, ValueRange,
};
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Accept,
    Ignore,
    HardDecline,
    SoftDecline,
    Skip,
    EditPattern,
    Kind,
    ReadFrom,
    SearchIn,
    Manual,
    NextAlternative,
    Unless,
    Vocabulary,
    Range,
    OnMultiple,
    DiscardEdits,
    Preview,
    Undo,
    NameResidual,
    Quit,
}

type KeyBinding = (Action, char, &'static str);

impl Action {
    const KEY_BINDINGS: [KeyBinding; 20] = [
        (Self::Accept, 'a', messages::ACTION_ACCEPT),
        (Self::Ignore, 'i', messages::ACTION_IGNORE),
        (Self::HardDecline, 'x', messages::ACTION_HARD_DECLINE),
        (Self::SoftDecline, 'd', messages::ACTION_SOFT_DECLINE),
        (Self::Skip, 's', messages::ACTION_SKIP),
        (Self::EditPattern, 'e', messages::ACTION_EDIT_PATTERN),
        (Self::Kind, 't', messages::ACTION_KIND),
        (Self::ReadFrom, 'l', messages::ACTION_READ_FROM),
        (Self::SearchIn, 'c', messages::ACTION_SEARCH_IN),
        (Self::Manual, 'm', messages::ACTION_MANUAL),
        (
            Self::NextAlternative,
            'n',
            messages::ACTION_NEXT_ALTERNATIVE,
        ),
        (Self::Unless, 'w', messages::ACTION_UNLESS),
        (Self::Vocabulary, 'v', messages::ACTION_VOCABULARY),
        (Self::Range, 'g', messages::ACTION_RANGE),
        (Self::OnMultiple, 'o', messages::ACTION_ON_MULTIPLE),
        (Self::DiscardEdits, 'z', messages::ACTION_DISCARD_EDITS),
        (Self::Preview, 'p', messages::ACTION_PREVIEW),
        (Self::Undo, 'u', messages::ACTION_UNDO),
        (Self::NameResidual, 'r', messages::ACTION_NAME_RESIDUAL),
        (Self::Quit, 'q', messages::ACTION_QUIT),
    ];
    const MENU_ITEMS_PER_LINE: usize = 7;

    fn from_key(key: char) -> Option<Self> {
        let key = key.to_ascii_lowercase();
        Self::KEY_BINDINGS
            .into_iter()
            .find(|&(_, bound, _)| bound == key)
            .map(|(action, _, _)| action)
    }

    fn is_available(self, session: &ReviewSession) -> bool {
        let draft = session.current();
        match self {
            Self::Accept | Self::Ignore | Self::EditPattern | Self::Kind | Self::Unless => {
                draft.is_some()
            }
            Self::HardDecline | Self::SoftDecline | Self::Skip => {
                draft.is_some_and(|draft| draft.proposal().is_some())
            }
            Self::NextAlternative => !session.alternatives().is_empty(),
            Self::ReadFrom => draft.is_some() && session.recipe().has_extracted_columns(),
            Self::SearchIn => session.recipe().has_extracted_columns(),
            Self::Vocabulary => draft.is_some_and(RuleDraft::has_vocabulary),
            Self::Range | Self::OnMultiple => draft.is_some_and(RuleDraft::extracts_values),
            Self::DiscardEdits => draft.is_some_and(RuleDraft::is_edited),
            Self::Undo => session.can_undo(),
            Self::Manual | Self::Preview | Self::NameResidual | Self::Quit => true,
        }
    }

    fn menu(session: &ReviewSession) -> String {
        let items: Vec<String> = Self::KEY_BINDINGS
            .into_iter()
            .filter(|(action, _, _)| action.is_available(session))
            .map(|(_, key, label)| format!("[{}] {label}", style(key).bold()))
            .collect();
        items
            .chunks(Self::MENU_ITEMS_PER_LINE)
            .map(|line| line.join("  "))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

enum Flow {
    Continue,
    Quit,
}

pub struct ReviewLoop {
    session: ReviewSession,
    terminal: Terminal,
    recipe_path: PathBuf,
}

impl ReviewLoop {
    const PREVIEW_ROWS: usize = 12;

    pub fn new(session: ReviewSession, terminal: Terminal, recipe_path: PathBuf) -> Self {
        Self {
            session,
            terminal,
            recipe_path,
        }
    }

    pub fn run(mut self) -> anyhow::Result<ReviewSession> {
        loop {
            self.terminal.clear()?;
            println!("{}", ReviewScreen::new(&self.session));
            println!("{}", Action::menu(&self.session));
            let key = self.terminal.key()?;
            let Some(action) =
                Action::from_key(key).filter(|action| action.is_available(&self.session))
            else {
                continue;
            };
            let decisions_before = self.session.decisions();
            match self.perform(action) {
                Ok(Flow::Quit) => break,
                Ok(Flow::Continue) => {}
                Err(error) => {
                    print!("{}", Failure::new(&error));
                    self.terminal.wait_for_key(messages::PRESS_ANY_KEY)?;
                }
            }
            if self.session.decisions() != decisions_before {
                self.session.recipe().save(&self.recipe_path)?;
            }
        }
        self.session.recipe().save(&self.recipe_path)?;
        Ok(self.session)
    }

    fn perform(&mut self, action: Action) -> anyhow::Result<Flow> {
        match action {
            Action::Accept => self.accept()?,
            Action::Ignore => {
                self.session.ignore()?;
            }
            Action::HardDecline => self.session.hard_decline()?,
            Action::SoftDecline => self.session.soft_decline()?,
            Action::Skip => self.session.skip()?,
            Action::EditPattern => self.edit_pattern()?,
            Action::Kind => self.set_kind()?,
            Action::ReadFrom => self.read_from()?,
            Action::SearchIn => self.search_in()?,
            Action::Manual => self.add_manual()?,
            Action::NextAlternative => self.session.next_alternative()?,
            Action::Unless => self.set_unless()?,
            Action::Vocabulary => self.edit_vocabulary()?,
            Action::Range => self.set_range()?,
            Action::OnMultiple => self.set_on_multiple()?,
            Action::DiscardEdits => self.session.discard_edits()?,
            Action::Preview => self.show_preview()?,
            Action::Undo => self.session.undo()?,
            Action::NameResidual => self.name_residual()?,
            Action::Quit => return Ok(Flow::Quit),
        }
        Ok(Flow::Continue)
    }

    fn accept(&mut self) -> anyhow::Result<()> {
        let Some(draft) = self.session.current() else {
            return Ok(());
        };
        if !draft.kind().produces_column() {
            self.session.ignore()?;
            return Ok(());
        }
        let suggested = draft.suggested_name().unwrap_or_default().to_string();
        let name = self
            .terminal
            .line_with_default(messages::PROMPT_COLUMN_NAME, &suggested)?;
        if name.trim().is_empty() {
            return Ok(());
        }
        let extracts_values = self
            .session
            .current()
            .is_some_and(RuleDraft::extracts_values);
        if extracts_values && self.session.settings().ask_missing_value {
            let missing_value = self.terminal.line(messages::PROMPT_MISSING_VALUE)?;
            self.session.set_missing_value(&missing_value)?;
        }
        self.session.accept(&name)?;
        Ok(())
    }

    fn edit_pattern(&mut self) -> anyhow::Result<()> {
        let Some(draft) = self.session.current() else {
            return Ok(());
        };
        let current = draft.step().rule().effective_pattern()?;
        if let Some(pattern) = self.confirmed_pattern(&current, ReviewSession::try_pattern)? {
            self.session.edit_pattern(&pattern)?;
        }
        Ok(())
    }

    fn set_kind(&mut self) -> anyhow::Result<()> {
        if let Some(kind) = self.chosen_kind()? {
            self.session.set_kind(kind)?;
        }
        Ok(())
    }

    fn read_from(&mut self) -> anyhow::Result<()> {
        let columns = self.session.readable_columns();
        let options: Vec<(usize, &str)> = columns.iter().map(String::as_str).enumerate().collect();
        if let Some(chosen) = self.choose(messages::PROMPT_READ_FROM, &options)? {
            self.session.read_from(&columns[chosen])?;
        }
        Ok(())
    }

    /// Starts searching an extracted column for rules, or stops it where it is searched.
    fn search_in(&mut self) -> anyhow::Result<()> {
        let columns: Vec<(StepId, String)> = self
            .session
            .recipe()
            .ordered_steps()
            .filter_map(|(id, step)| {
                let mut label = step.extracted_column()?.to_string();
                if self.session.searches_in(id) {
                    label = format!("{label} ({})", messages::SEARCHED);
                }
                Some((id.clone(), label))
            })
            .collect();
        let options: Vec<(usize, &str)> = columns
            .iter()
            .enumerate()
            .map(|(place, (_, label))| (place, label.as_str()))
            .collect();
        let Some(chosen) = self.choose(messages::PROMPT_SEARCH_IN, &options)? else {
            return Ok(());
        };
        let id = &columns[chosen].0;
        if self.session.searches_in(id) {
            self.session.stop_searching_in(id)?;
        } else {
            self.session.search_in(id)?;
        }
        Ok(())
    }

    fn chosen_kind(&mut self) -> anyhow::Result<Option<StepKind>> {
        let kinds: Vec<(StepKind, &str)> = StepKind::ALL
            .into_iter()
            .map(|kind| (kind, kind.label()))
            .collect();
        self.choose(messages::PROMPT_STEP_KIND, &kinds)
    }

    fn add_manual(&mut self) -> anyhow::Result<()> {
        let Some(kind) = self.chosen_kind()? else {
            return Ok(());
        };
        let name = if kind.produces_column() {
            self.terminal.line(messages::PROMPT_COLUMN_NAME)?
        } else {
            String::new()
        };
        if let Some(pattern) = self.confirmed_pattern("", |session, pattern| {
            Ok(PatternEdit {
                stats: session.evaluate_pattern(kind, pattern)?,
                stops_correcting_typos: false,
            })
        })? {
            self.session.add_manual(kind, &name, &pattern)?;
        }
        Ok(())
    }

    fn confirmed_pattern(
        &mut self,
        initial: &str,
        try_pattern: impl Fn(&ReviewSession, &str) -> splitter_core::Result<PatternEdit>,
    ) -> anyhow::Result<Option<String>> {
        let mut initial = initial.to_string();
        loop {
            let pattern = self
                .terminal
                .line_with_default(messages::PROMPT_PATTERN, &initial)?;
            if pattern.trim().is_empty() {
                return Ok(None);
            }
            match try_pattern(&self.session, &pattern) {
                Ok(edit) => {
                    println!("{}", StatsLine(&edit.stats));
                    if edit.stops_correcting_typos {
                        println!("{}", messages::NOTE_TYPOS_NOT_CORRECTED);
                    }
                    let confirmed = self.terminal.confirm(messages::PROMPT_USE_PATTERN)?;
                    return Ok(confirmed.then_some(pattern));
                }
                Err(error) => {
                    print!("{}", Failure::new(&error.into()));
                    initial = pattern;
                }
            }
        }
    }

    fn set_unless(&mut self) -> anyhow::Result<()> {
        let current = self
            .session
            .current()
            .and_then(|draft| draft.step().rule().unless.clone())
            .unwrap_or_default();
        let unless = self
            .terminal
            .line_with_default(messages::PROMPT_UNLESS, &current)?;
        self.session.set_unless(Some(&unless))?;
        Ok(())
    }

    fn set_range(&mut self) -> anyhow::Result<()> {
        const REMOVE: &str = "-";
        let suggested = self.session.suggested_range()?;
        let hint = suggested.map_or_else(String::new, |range| {
            format!("{} {} {}", messages::SUGGESTED, range.min, range.max)
        });
        let answer = self
            .terminal
            .line(&format!("{} ({hint})", messages::PROMPT_RANGE))?;
        let range = match answer.trim() {
            "" => suggested,
            REMOVE => None,
            bounds => Some(Self::parse_range(bounds)?),
        };
        self.session.set_range(range)?;
        Ok(())
    }

    fn parse_range(bounds: &str) -> anyhow::Result<ValueRange> {
        let numbers: Vec<f64> = bounds
            .split_whitespace()
            .filter_map(ValueRange::parse_number)
            .collect();
        match numbers.as_slice() {
            [min, max] => Ok(ValueRange::between(*min, *max)),
            _ => anyhow::bail!(messages::INVALID_RANGE),
        }
    }

    fn set_on_multiple(&mut self) -> anyhow::Result<()> {
        let modes: Vec<(OnMultiple, &str)> = OnMultiple::ALL
            .into_iter()
            .map(|mode| (mode, mode.label()))
            .collect();
        if let Some(mode) = self.choose(messages::PROMPT_ON_MULTIPLE, &modes)? {
            self.session.set_on_multiple(mode)?;
        }
        Ok(())
    }

    fn edit_vocabulary(&mut self) -> anyhow::Result<()> {
        let entries = self.session.vocabulary()?;
        let mut kept: BTreeSet<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kept)
            .map(|(index, _)| index)
            .collect();
        loop {
            println!("{}", VocabularyList::new(&entries, &kept));
            let answer = self.terminal.line(messages::PROMPT_TOGGLE_VALUES)?;
            if answer.trim().is_empty() {
                break;
            }
            for index in answer.split_whitespace().filter_map(Self::list_index) {
                if index < entries.len() && !kept.remove(&index) {
                    kept.insert(index);
                }
            }
        }
        let values: Vec<String> = kept
            .iter()
            .map(|index| entries[*index].value.clone())
            .collect();
        self.session.keep_values(&values)?;
        Ok(())
    }

    fn show_preview(&mut self) -> anyhow::Result<()> {
        let preview = self.session.preview(Self::PREVIEW_ROWS, PreviewRows::All)?;
        println!("{}", PreviewTable(&preview));
        self.terminal.wait_for_key(messages::PRESS_ANY_KEY)?;
        Ok(())
    }

    fn name_residual(&mut self) -> anyhow::Result<()> {
        let name = self.terminal.line(messages::PROMPT_RESIDUAL_NAME)?;
        if !name.trim().is_empty() {
            self.session.name_residual(&name)?;
        }
        Ok(())
    }

    fn choose<T: Copy>(
        &mut self,
        prompt: &str,
        options: &[(T, &str)],
    ) -> anyhow::Result<Option<T>> {
        for (number, (_, label)) in options.iter().enumerate() {
            println!("  {}  {label}", number + 1);
        }
        let answer = self.terminal.line(prompt)?;
        Ok(Self::list_index(answer.trim())
            .and_then(|index| options.get(index))
            .map(|(option, _)| *option))
    }

    fn list_index(number: &str) -> Option<usize> {
        number.parse::<usize>().ok()?.checked_sub(1)
    }
}
