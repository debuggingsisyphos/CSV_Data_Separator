use crate::messages;
use crate::review::Command;
use crate::widgets::{entered, highlighted, stats_summary, value_counts};
use eframe::egui::{Button, ComboBox, Grid, RichText, TextEdit, TextStyle, Ui};
use splitter_core::{
    OnMultiple, PatternStats, ProposalDraft, ProposalKind, ReviewSession, Step, StepKind,
    ValueRange, VocabularyEntry,
};

#[derive(Default)]
pub struct PatternCheck {
    checked: Option<(StepKind, String)>,
    outcome: Option<Result<PatternStats, String>>,
}

impl PatternCheck {
    pub fn show(&mut self, ui: &mut Ui, session: &ReviewSession, kind: StepKind, pattern: &str) {
        let current = Some((kind, pattern.to_string()));
        if self.checked != current {
            self.outcome = (!pattern.trim().is_empty()).then(|| {
                session
                    .evaluate_pattern(kind, pattern)
                    .map_err(|error| error.to_string())
            });
            self.checked = current;
        }
        match &self.outcome {
            Some(Ok(stats)) => ui.label(stats_summary(stats)),
            Some(Err(error)) => ui.colored_label(ui.visuals().error_fg_color, error),
            None => ui.weak(messages::ENTER_REGEX),
        };
    }

    pub fn is_valid(&self) -> bool {
        matches!(self.outcome, Some(Ok(_)))
    }
}

pub struct ProposalEditor {
    pattern: String,
    pattern_check: PatternCheck,
    unless: String,
    range_min: String,
    range_max: String,
    missing_value: String,
    vocabulary: Vec<VocabularyEntry>,
}

impl ProposalEditor {
    const TOP_VALUES_SHOWN: usize = 10;
    const NUMBER_FIELD_WIDTH: f32 = 80.0;
    const SECTION_SPACING: f32 = 8.0;
    const VOCABULARY_COLUMNS: usize = 4;

    pub fn for_current(session: &ReviewSession) -> Option<Self> {
        let draft = session.current()?;
        let rule = draft.step().rule();
        let extraction = match draft.step() {
            Step::ExtractValue(extraction) => Some(extraction),
            _ => None,
        };
        let range = extraction.and_then(|extraction| extraction.range);
        let vocabulary = if draft.kind() == ProposalKind::Category {
            session.vocabulary().unwrap_or_default()
        } else {
            Vec::new()
        };
        Some(Self {
            pattern: rule.effective_pattern().unwrap_or_default(),
            pattern_check: PatternCheck::default(),
            unless: rule.unless.clone().unwrap_or_default(),
            range_min: range.map(|range| range.min.to_string()).unwrap_or_default(),
            range_max: range.map(|range| range.max.to_string()).unwrap_or_default(),
            missing_value: extraction
                .map(|extraction| extraction.missing_value.clone())
                .unwrap_or_default(),
            vocabulary,
        })
    }

    pub fn show(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let draft = session.current()?;
        Self::header(ui, session, draft);
        let mut command = self.rule_section(ui, session, draft);
        if draft.extracts_values() {
            command = command.or(self.value_settings(ui, session, draft));
        }
        if !self.vocabulary.is_empty() {
            command = command.or(self.vocabulary_section(ui));
        }
        Self::results_section(ui, draft.stats());
        command.or(Self::alternatives_section(ui, session))
    }

    fn header(ui: &mut Ui, session: &ReviewSession, draft: &ProposalDraft) {
        let candidate = &draft.proposal().candidate;
        ui.horizontal_wrapped(|ui| {
            ui.heading(format!(
                "{} {} · {} {}",
                messages::PROPOSAL,
                draft.rank(),
                session.queue_len(),
                messages::OPEN
            ));
            ui.strong(candidate.kind.label().to_uppercase());
            ui.weak(candidate.proposer);
            if draft.is_edited() {
                ui.colored_label(ui.visuals().warn_fg_color, messages::EDITED);
            }
        });
        ui.label(RichText::new(&candidate.display).monospace().heading());
        ui.strong(stats_summary(draft.stats()));
    }

    fn rule_section(
        &mut self,
        ui: &mut Ui,
        session: &ReviewSession,
        draft: &ProposalDraft,
    ) -> Option<Command> {
        let mut command = None;
        let current = draft.step().rule();
        let current_pattern = current.effective_pattern().unwrap_or_default();
        let current_unless = current.unless.clone().unwrap_or_default();
        ui.add_space(Self::SECTION_SPACING);
        Grid::new("rule").num_columns(2).show(ui, |ui| {
            ui.label(messages::REGEX);
            ui.add(
                TextEdit::multiline(&mut self.pattern)
                    .font(TextStyle::Monospace)
                    .desired_rows(1)
                    .desired_width(f32::INFINITY),
            );
            ui.end_row();
            if self.pattern != current_pattern {
                ui.label("");
                ui.horizontal_wrapped(|ui| {
                    self.pattern_check
                        .show(ui, session, draft.step().kind(), &self.pattern);
                    let usable = self.pattern_check.is_valid();
                    if ui
                        .add_enabled(usable, Button::new(messages::USE_REGEX))
                        .clicked()
                    {
                        command = Some(Command::EditPattern(self.pattern.clone()));
                    }
                    if ui.button(messages::RESET_TEXT).clicked() {
                        self.pattern = current_pattern.clone();
                    }
                });
                ui.end_row();
            }
            ui.label(messages::UNLESS)
                .on_hover_text(messages::UNLESS_HINT);
            ui.horizontal(|ui| {
                let field = ui.add(
                    TextEdit::singleline(&mut self.unless)
                        .font(TextStyle::Monospace)
                        .hint_text(messages::UNLESS_PLACEHOLDER),
                );
                let changed = self.unless != current_unless;
                let set = ui
                    .add_enabled(changed, Button::new(messages::SET))
                    .clicked();
                if changed && (set || entered(&field, ui)) {
                    command = Some(Command::SetUnless(self.unless.clone()));
                }
            });
            ui.end_row();
        });
        let discard = Button::new(messages::DISCARD_EDITS);
        if ui
            .add_enabled(draft.is_edited(), discard)
            .on_hover_text(messages::DISCARD_EDITS_HINT)
            .clicked()
        {
            command = Some(Command::DiscardEdits);
        }
        command
    }

    fn value_settings(
        &mut self,
        ui: &mut Ui,
        session: &ReviewSession,
        draft: &ProposalDraft,
    ) -> Option<Command> {
        let Step::ExtractValue(extraction) = draft.step() else {
            return None;
        };
        let mut command = None;
        ui.add_space(Self::SECTION_SPACING);
        Grid::new("value_settings").num_columns(2).show(ui, |ui| {
            ui.label(messages::RANGE)
                .on_hover_text(messages::RANGE_HINT);
            ui.horizontal(|ui| {
                let width = Self::NUMBER_FIELD_WIDTH;
                ui.add(TextEdit::singleline(&mut self.range_min).desired_width(width));
                ui.label("–");
                ui.add(TextEdit::singleline(&mut self.range_max).desired_width(width));
                let typed = self.typed_range();
                let set = Button::new(messages::SET);
                if ui.add_enabled(typed.is_some(), set).clicked() {
                    command = Some(Command::SetRange(typed));
                }
                if ui.button(messages::SUGGEST).clicked() {
                    self.suggest_range(session);
                }
                if ui
                    .add_enabled(extraction.range.is_some(), Button::new(messages::REMOVE))
                    .clicked()
                {
                    command = Some(Command::SetRange(None));
                }
            });
            ui.end_row();
            ui.label(messages::ON_MULTIPLE)
                .on_hover_text(messages::ON_MULTIPLE_HINT);
            let mut mode = extraction.on_multiple;
            ComboBox::from_id_salt("on_multiple")
                .selected_text(mode.label())
                .show_ui(ui, |ui| {
                    for option in OnMultiple::ALL {
                        ui.selectable_value(&mut mode, option, option.label());
                    }
                });
            if mode != extraction.on_multiple {
                command = Some(Command::SetOnMultiple(mode));
            }
            ui.end_row();
            ui.label(messages::MISSING_VALUE)
                .on_hover_text(messages::MISSING_VALUE_HINT);
            ui.horizontal(|ui| {
                let field = ui.text_edit_singleline(&mut self.missing_value);
                let changed = self.missing_value != extraction.missing_value;
                let set = ui
                    .add_enabled(changed, Button::new(messages::SET))
                    .clicked();
                if changed && (set || entered(&field, ui)) {
                    command = Some(Command::SetMissingValue(self.missing_value.clone()));
                }
            });
            ui.end_row();
        });
        command
    }

    fn typed_range(&self) -> Option<ValueRange> {
        Some(ValueRange {
            min: ValueRange::parse_number(&self.range_min)?,
            max: ValueRange::parse_number(&self.range_max)?,
        })
    }

    fn suggest_range(&mut self, session: &ReviewSession) {
        if let Ok(Some(range)) = session.suggested_range() {
            self.range_min = range.min.to_string();
            self.range_max = range.max.to_string();
        }
    }

    fn vocabulary_section(&mut self, ui: &mut Ui) -> Option<Command> {
        ui.add_space(Self::SECTION_SPACING);
        ui.strong(messages::VOCABULARY)
            .on_hover_text(messages::VOCABULARY_HINT);
        let mut toggled = false;
        Grid::new("vocabulary").show(ui, |ui| {
            for (index, entry) in self.vocabulary.iter_mut().enumerate() {
                let label = format!("{} ({})", entry.value, entry.rows);
                toggled |= ui.checkbox(&mut entry.kept, label).changed();
                if (index + 1) % Self::VOCABULARY_COLUMNS == 0 {
                    ui.end_row();
                }
            }
        });
        toggled.then(|| {
            let kept = self
                .vocabulary
                .iter()
                .filter(|entry| entry.kept)
                .map(|entry| entry.value.clone())
                .collect();
            Command::KeepValues(kept)
        })
    }

    fn results_section(ui: &mut Ui, stats: &PatternStats) {
        ui.add_space(Self::SECTION_SPACING);
        ui.label(format!(
            "{}: {}",
            messages::TOP_VALUES,
            value_counts(&stats.top_values, Self::TOP_VALUES_SHOWN)
        ));
        ui.add_space(Self::SECTION_SPACING);
        ui.strong(messages::EXAMPLES);
        Grid::new("examples").striped(true).show(ui, |ui| {
            for example in &stats.examples {
                ui.label(highlighted(ui, &example.cell, &example.spans));
                ui.strong(&example.value);
                ui.end_row();
            }
        });
        if stats.non_matching.is_empty() {
            return;
        }
        ui.add_space(Self::SECTION_SPACING);
        ui.strong(messages::NO_MATCH);
        for cell in &stats.non_matching {
            ui.weak(cell);
        }
    }

    fn alternatives_section(ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let alternatives = session.alternatives();
        if alternatives.is_empty() {
            return None;
        }
        ui.add_space(Self::SECTION_SPACING);
        ui.strong(messages::ALTERNATIVES);
        for alternative in alternatives {
            ui.monospace(&alternative.candidate.display);
        }
        ui.button(messages::NEXT_ALTERNATIVE)
            .clicked()
            .then_some(Command::NextAlternative)
    }
}
