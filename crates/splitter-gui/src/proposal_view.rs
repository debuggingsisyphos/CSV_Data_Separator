use crate::graphics::ShareRing;
use crate::messages;
use crate::review::Command;
use crate::widgets::{entered, stats_summary, value_counts, value_lines};
use eframe::egui::{
    Align, Button, CollapsingHeader, ComboBox, Grid, Layout, RichText, ScrollArea, TextEdit,
    TextStyle, Ui,
};
use splitter_core::{
    FieldStatus, OnMultiple, PatternStats, ProposalDraft, ProposalKind, ReviewSession, Step,
    StepKind, ValueExtraction, ValueRange, VocabularyEntry,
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

pub struct ProposalSummary<'a> {
    pub session: &'a ReviewSession,
    pub draft: &'a ProposalDraft,
}

impl ProposalSummary<'_> {
    const TOP_VALUES_SHOWN: usize = 6;
    const TOP_VALUES_ON_HOVER: usize = 20;

    pub fn show(&self, ui: &mut Ui) {
        self.headline(ui);
        self.figures(ui);
    }

    fn headline(&self, ui: &mut Ui) {
        let candidate = &self.draft.proposal().candidate;
        ui.horizontal_wrapped(|ui| {
            ui.strong(candidate.kind.label().to_uppercase())
                .on_hover_text(format!("{} {}", messages::PROPOSED_BY, candidate.proposer));
            ui.label(RichText::new(&candidate.display).monospace().heading());
            if self.draft.is_edited() {
                ui.colored_label(ui.visuals().warn_fg_color, messages::EDITED)
                    .on_hover_text(messages::EDITED_HINT);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak(format!(
                    "{} {} · {} {}",
                    messages::PROPOSAL,
                    self.draft.rank(),
                    self.session.queue_len(),
                    messages::OPEN
                ));
            });
        });
    }

    fn figures(&self, ui: &mut Ui) {
        let stats = self.draft.stats();
        ui.horizontal_wrapped(|ui| {
            ShareRing::labelled(ui, stats.coverage, messages::COVERAGE)
                .on_hover_text(messages::COVERAGE_HINT);
            ShareRing::labelled(ui, stats.uniqueness, messages::UNIQUE)
                .on_hover_text(messages::UNIQUE_HINT);
            ui.separator();
            ui.label(format!(
                "{} {}: {}",
                stats.distinct_values,
                messages::DISTINCT,
                value_counts(&stats.top_values, Self::TOP_VALUES_SHOWN)
            ))
            .on_hover_text(value_lines(&stats.top_values, Self::TOP_VALUES_ON_HOVER));
            let ambiguous = FieldStatus::Ambiguous;
            Self::problem_count(
                ui,
                stats.ambiguous_rows,
                ambiguous,
                messages::AMBIGUOUS_HINT,
            );
            let out_of_range = FieldStatus::OutOfRange;
            Self::problem_count(
                ui,
                stats.out_of_range_rows,
                out_of_range,
                messages::RANGE_HINT,
            );
            if !stats.non_matching.is_empty() {
                ui.separator();
                ui.weak(messages::NO_MATCH)
                    .on_hover_text(stats.non_matching.join("\n"));
            }
        });
    }

    fn problem_count(ui: &mut Ui, rows: usize, status: FieldStatus, hint: &str) {
        if rows == 0 {
            return;
        }
        ui.separator();
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("{rows} {}", status.label()),
        )
        .on_hover_text(hint);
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
    const NUMBER_FIELD_WIDTH: f32 = 80.0;
    const SECTION_SPACING: f32 = 8.0;
    const VOCABULARY_COLUMNS: usize = 4;
    const MAX_HEIGHT: f32 = 320.0;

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
        CollapsingHeader::new(messages::REFINE)
            .id_salt("refine")
            .default_open(false)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .max_height(Self::MAX_HEIGHT)
                    .min_scrolled_height(Self::MAX_HEIGHT)
                    .show(ui, |ui| self.contents(ui, session, draft))
                    .inner
            })
            .body_returned
            .flatten()
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        session: &ReviewSession,
        draft: &ProposalDraft,
    ) -> Option<Command> {
        let mut command = None;
        if !self.vocabulary.is_empty() {
            command = self.vocabulary_section(ui);
        }
        let settings = Grid::new("refine_settings")
            .num_columns(2)
            .show(ui, |ui| {
                let mut command = None;
                if let Step::ExtractValue(extraction) = draft.step() {
                    if draft.kind() == ProposalKind::Value {
                        command = self.range_row(ui, session, extraction);
                    }
                    command = command.or(Self::on_multiple_row(ui, extraction));
                    command = command.or(self.missing_value_row(ui, extraction));
                }
                command.or(self.unless_row(ui, draft))
            })
            .inner;
        command = command.or(settings);
        command = command.or(self.regex_section(ui, session, draft));
        command = command.or(Self::alternatives_section(ui, session));
        ui.add_space(Self::SECTION_SPACING);
        let discard = Button::new(messages::DISCARD_EDITS);
        let discarded = ui
            .add_enabled(draft.is_edited(), discard)
            .on_hover_text(messages::DISCARD_EDITS_HINT)
            .clicked();
        command.or(discarded.then_some(Command::DiscardEdits))
    }

    fn unless_row(&mut self, ui: &mut Ui, draft: &ProposalDraft) -> Option<Command> {
        let current = draft.step().rule().unless.clone().unwrap_or_default();
        ui.label(messages::UNLESS)
            .on_hover_text(messages::UNLESS_HINT);
        let command = ui
            .horizontal(|ui| {
                let field = ui.add(
                    TextEdit::singleline(&mut self.unless)
                        .font(TextStyle::Monospace)
                        .hint_text(messages::UNLESS_PLACEHOLDER),
                );
                let changed = self.unless != current;
                let set = ui
                    .add_enabled(changed, Button::new(messages::SET))
                    .clicked();
                (changed && (set || entered(&field, ui)))
                    .then(|| Command::SetUnless(self.unless.clone()))
            })
            .inner;
        ui.end_row();
        command
    }

    fn regex_section(
        &mut self,
        ui: &mut Ui,
        session: &ReviewSession,
        draft: &ProposalDraft,
    ) -> Option<Command> {
        let current = draft.step().rule().effective_pattern().unwrap_or_default();
        CollapsingHeader::new(messages::ADVANCED_REGEX)
            .id_salt("advanced_regex")
            .default_open(false)
            .show(ui, |ui| {
                ui.add(
                    TextEdit::multiline(&mut self.pattern)
                        .font(TextStyle::Monospace)
                        .desired_rows(1)
                        .desired_width(f32::INFINITY),
                );
                if self.pattern == current {
                    return None;
                }
                ui.horizontal_wrapped(|ui| {
                    self.pattern_check
                        .show(ui, session, draft.step().kind(), &self.pattern);
                    let usable = self.pattern_check.is_valid();
                    let used = ui
                        .add_enabled(usable, Button::new(messages::USE_REGEX))
                        .clicked();
                    if ui.button(messages::RESET_TEXT).clicked() {
                        self.pattern = current.clone();
                    }
                    used.then(|| Command::EditPattern(self.pattern.clone()))
                })
                .inner
            })
            .body_returned
            .flatten()
    }

    fn range_row(
        &mut self,
        ui: &mut Ui,
        session: &ReviewSession,
        extraction: &ValueExtraction,
    ) -> Option<Command> {
        ui.label(messages::RANGE)
            .on_hover_text(messages::RANGE_HINT);
        let command = ui
            .horizontal(|ui| {
                let width = Self::NUMBER_FIELD_WIDTH;
                ui.add(TextEdit::singleline(&mut self.range_min).desired_width(width));
                ui.label("–");
                ui.add(TextEdit::singleline(&mut self.range_max).desired_width(width));
                let typed = self.typed_range();
                let set = Button::new(messages::SET);
                let mut command = ui
                    .add_enabled(typed.is_some(), set)
                    .clicked()
                    .then_some(Command::SetRange(typed));
                if ui.button(messages::SUGGEST).clicked() {
                    self.suggest_range(session);
                }
                let remove = Button::new(messages::REMOVE);
                if ui.add_enabled(extraction.range.is_some(), remove).clicked() {
                    command = Some(Command::SetRange(None));
                }
                command
            })
            .inner;
        ui.end_row();
        command
    }

    fn on_multiple_row(ui: &mut Ui, extraction: &ValueExtraction) -> Option<Command> {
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
        ui.end_row();
        (mode != extraction.on_multiple).then_some(Command::SetOnMultiple(mode))
    }

    fn missing_value_row(&mut self, ui: &mut Ui, extraction: &ValueExtraction) -> Option<Command> {
        ui.label(messages::MISSING_VALUE)
            .on_hover_text(messages::MISSING_VALUE_HINT);
        let command = ui
            .horizontal(|ui| {
                let field = ui.text_edit_singleline(&mut self.missing_value);
                let changed = self.missing_value != extraction.missing_value;
                let set = ui
                    .add_enabled(changed, Button::new(messages::SET))
                    .clicked();
                (changed && (set || entered(&field, ui)))
                    .then(|| Command::SetMissingValue(self.missing_value.clone()))
            })
            .inner;
        ui.end_row();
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
        ui.add_space(Self::SECTION_SPACING);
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
