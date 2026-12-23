use crate::graphics::ShareRing;
use crate::language::texts;
use crate::regex_field::RegexField;
use crate::review::Command;
use crate::widgets::{entered, focus_once_opened, stats_summary, value_counts, value_lines};
use eframe::egui::{
    Align, Button, CollapsingHeader, ComboBox, Grid, Layout, RichText, ScrollArea, TextEdit, Ui,
};
use splitter_core::{
    ColumnChange, CorrectionEntry, DraftOrigin, FieldStatus, OnMultiple, PatternEdit, PatternStats,
    ReviewSession, RuleDraft, Step, StepKind, ValueExtraction, ValueRange, VocabularyEntry,
};

#[derive(Default)]
pub struct PatternCheck {
    checked: Option<(StepKind, String)>,
    outcome: Option<Result<PatternEdit, String>>,
}

impl PatternCheck {
    pub fn show(&mut self, ui: &mut Ui, session: &ReviewSession, kind: StepKind, pattern: &str) {
        let current = Some((kind, pattern.to_string()));
        if self.checked != current {
            self.outcome = (!pattern.trim().is_empty()).then(|| {
                session
                    .try_pattern(pattern)
                    .map_err(|error| error.to_string())
            });
            self.checked = current;
        }
        match &self.outcome {
            Some(Ok(edit)) => {
                ui.label(stats_summary(&edit.stats));
                shared_claims(ui, &edit.stats);
                if edit.stops_correcting_typos {
                    ui.colored_label(ui.visuals().warn_fg_color, texts().typos_not_corrected)
                        .on_hover_text(texts().typos_not_corrected_hint);
                }
            }
            Some(Err(error)) => {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    RichText::new(error).monospace(),
                );
            }
            None => {
                ui.weak(texts().enter_regex);
            }
        }
    }

    pub fn is_valid(&self) -> bool {
        matches!(self.outcome, Some(Ok(_)))
    }
}

pub struct ProposalSummary<'a> {
    pub session: &'a ReviewSession,
    pub draft: &'a RuleDraft,
    pub changed_readers: &'a [ColumnChange],
}

impl ProposalSummary<'_> {
    const TOP_VALUES_SHOWN: usize = 6;
    const TOP_VALUES_ON_HOVER: usize = 20;

    pub fn show(&self, ui: &mut Ui) {
        self.headline(ui);
        self.figures(ui);
        self.links(ui);
    }

    /// The extracted column the rule reads, and what changes in the columns that read from it.
    fn links(&self, ui: &mut Ui) {
        let says = &texts().links;
        if let Some(fill) = self.session.rows_with_source() {
            let filled = texts().number(fill.filled);
            let note = says
                .filled_rows
                .fill(&[&fill.column, &filled, &texts().rows.of(fill.rows)]);
            ui.weak(note).on_hover_text(says.filled_rows_hint);
        }
        for change in self.changed_readers {
            let note = says
                .also_changes
                .fill(&[&change.column, &texts().rows.of(change.rows)]);
            ui.colored_label(ui.visuals().warn_fg_color, note)
                .on_hover_text(says.also_changes_hint);
        }
    }

    /// Where the rule comes from and its name, wrapping in the room the place in the queue on
    /// the right leaves.
    fn headline(&self, ui: &mut Ui) {
        let draft = self.draft;
        let (origin, place) = match draft.origin() {
            DraftOrigin::Proposal(queued) => {
                let kind = texts().proposal_kind(queued.proposal().candidate.kind);
                let place = format!(
                    "{} {} · {} {}",
                    texts().proposal,
                    queued.rank(),
                    self.session.queue_len(),
                    texts().open
                );
                (kind, place)
            }
            DraftOrigin::Manual => (texts().own_rule, String::new()),
            DraftOrigin::AcceptedStep(_) => (texts().changing_step, String::new()),
        };
        let display = match draft.display() {
            display if display.is_empty() => texts().no_pattern_yet.to_string(),
            display => display,
        };
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.weak(place);
                let wrapping = Layout::left_to_right(Align::Center).with_main_wrap(true);
                ui.with_layout(wrapping, |ui| {
                    ui.strong(origin.to_uppercase())
                        .on_hover_text(texts().proposed_by_whom(draft.proposer()));
                    self.column_check_mark(ui);
                    ui.label(RichText::new(display).monospace().heading());
                    if draft.is_edited() {
                        ui.colored_label(ui.visuals().warn_fg_color, texts().edited)
                            .on_hover_text(texts().edited_hint);
                    }
                });
            });
        });
    }

    fn column_check_mark(&self, ui: &mut Ui) {
        let prepared = self
            .draft
            .proposal()
            .and_then(|proposal| self.session.prepared_step(&proposal.id));
        let Some(prepared) = prepared else {
            return;
        };
        let mut hint = texts().column_check.rule(prepared.rule).to_string();
        if prepared.ignores() {
            hint = format!("{hint}\n{}", texts().from_column_check_ignore);
        }
        ui.weak(texts().from_column_check).on_hover_text(hint);
    }

    /// What the rule finds, in the figures its type writes: values have counts, uniqueness
    /// and problems; yes/no and noise rules only cover rows.
    fn figures(&self, ui: &mut Ui) {
        if self.draft.is_blank() {
            ui.weak(texts().enter_regex);
            return;
        }
        let stats = self.draft.stats();
        ui.horizontal_wrapped(|ui| {
            ShareRing::labelled(ui, stats.coverage, texts().coverage)
                .on_hover_text(texts().coverage_hint);
            if self.draft.extracts_values() {
                Self::value_figures(ui, stats);
            }
            if !stats.non_matching.is_empty() {
                ui.separator();
                ui.weak(texts().no_match)
                    .on_hover_text(stats.non_matching.join("\n"));
            }
        });
        shared_claims(ui, stats);
    }

    fn value_figures(ui: &mut Ui, stats: &PatternStats) {
        ShareRing::labelled(ui, stats.uniqueness, texts().unique)
            .on_hover_text(texts().unique_hint);
        ui.separator();
        ui.label(format!(
            "{}: {}",
            texts().distinct.of(stats.distinct_values),
            value_counts(&stats.top_values, Self::TOP_VALUES_SHOWN)
        ))
        .on_hover_text(value_lines(&stats.top_values, Self::TOP_VALUES_ON_HOVER));
        let ambiguous = FieldStatus::Ambiguous;
        Self::problem_count(ui, stats.ambiguous_rows, ambiguous, texts().ambiguous_hint);
        if stats.corrected_rows > 0 {
            ui.separator();
            ui.label(format!(
                "{} {}",
                stats.corrected_rows,
                texts().field_status(FieldStatus::Corrected)
            ))
            .on_hover_text(texts().corrected_hint);
        }
        let out_of_range = FieldStatus::OutOfRange;
        Self::problem_count(
            ui,
            stats.out_of_range_rows,
            out_of_range,
            texts().range_hint,
        );
    }

    fn problem_count(ui: &mut Ui, rows: usize, status: FieldStatus, hint: &str) {
        if rows == 0 {
            return;
        }
        ui.separator();
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("{} {}", texts().number(rows), texts().field_status(status)),
        )
        .on_hover_text(hint);
    }
}

fn shared_claims(ui: &mut Ui, stats: &PatternStats) {
    for claim in &stats.shared_claims {
        let note = texts()
            .shared_claim
            .fill(&[&claim.column, &texts().rows.of(claim.rows)]);
        ui.colored_label(ui.visuals().warn_fg_color, note)
            .on_hover_text(texts().shared_claim_hint);
    }
}

pub struct ProposalEditor {
    pattern: String,
    focus_pattern: bool,
    pattern_check: PatternCheck,
    unless: String,
    range_min: String,
    range_max: String,
    missing_value: String,
    vocabulary: Vec<VocabularyEntry>,
    corrections: Vec<CorrectionEntry>,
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
        let vocabulary = if draft.has_vocabulary() {
            session.vocabulary().unwrap_or_default()
        } else {
            Vec::new()
        };
        Some(Self {
            pattern: rule.effective_pattern().unwrap_or_default(),
            focus_pattern: draft.is_blank(),
            pattern_check: PatternCheck::default(),
            unless: rule.unless.clone().unwrap_or_default(),
            range_min: range.map(|range| range.min.to_string()).unwrap_or_default(),
            range_max: range.map(|range| range.max.to_string()).unwrap_or_default(),
            missing_value: extraction
                .map(|extraction| extraction.missing_value.clone())
                .unwrap_or_default(),
            vocabulary,
            corrections: session.corrections().unwrap_or_default(),
        })
    }

    /// An own rule starts from its regex, so its refinements are open, regex first, and kept
    /// open apart from those of the proposals.
    fn is_own_rule(draft: &RuleDraft) -> bool {
        matches!(draft.origin(), DraftOrigin::Manual)
    }

    /// The refinements of the open rule.
    pub fn show(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let draft = session.current()?;
        let own_rule = Self::is_own_rule(draft);
        CollapsingHeader::new(texts().refine)
            .id_salt(("refine", own_rule))
            .default_open(own_rule)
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
        draft: &RuleDraft,
    ) -> Option<Command> {
        let mut command = None;
        if !self.vocabulary.is_empty() {
            command = self.vocabulary_section(ui);
        }
        if !self.corrections.is_empty() {
            command = command.or(self.corrections_section(ui));
        }
        let own_rule = Self::is_own_rule(draft);
        if own_rule {
            command = command.or(self.regex_section(ui, session, draft));
        }
        let settings = Grid::new("refine_settings")
            .num_columns(2)
            .show(ui, |ui| {
                let mut command = None;
                if let Step::ExtractValue(extraction) = draft.step() {
                    if !draft.has_vocabulary() {
                        command = self.range_row(ui, session, extraction);
                    }
                    command = command.or(Self::on_multiple_row(ui, extraction));
                    command = command.or(self.missing_value_row(ui, extraction));
                }
                command.or(self.unless_row(ui, draft))
            })
            .inner;
        command = command.or(settings);
        if !own_rule {
            command = command.or(self.regex_section(ui, session, draft));
        }
        command = command.or(Self::alternatives_section(ui, session));
        ui.add_space(Self::SECTION_SPACING);
        let discard = Button::new(texts().discard_edits);
        let discarded = ui
            .add_enabled(draft.is_edited(), discard)
            .on_hover_text(texts().discard_edits_hint)
            .clicked();
        command.or(discarded.then_some(Command::DiscardEdits))
    }

    fn unless_row(&mut self, ui: &mut Ui, draft: &RuleDraft) -> Option<Command> {
        let current = draft.step().rule().unless.clone().unwrap_or_default();
        ui.label(texts().unless).on_hover_text(texts().unless_hint);
        let command = ui
            .horizontal(|ui| {
                let field = RegexField::new(&mut self.unless, "unless")
                    .hint(texts().unless_placeholder)
                    .show(ui);
                let changed = self.unless != current;
                let set = ui.add_enabled(changed, Button::new(texts().set)).clicked();
                (changed && (set || entered(&field, ui)))
                    .then(|| Command::SetUnless(self.unless.clone()))
            })
            .inner;
        ui.end_row();
        command
    }

    fn value_group(draft: &RuleDraft) -> Option<usize> {
        const FIRST_GROUP: usize = 1;
        match draft.step() {
            Step::ExtractValue(extraction) => Some(extraction.rule.group.unwrap_or(FIRST_GROUP)),
            _ => None,
        }
    }

    fn regex_section(
        &mut self,
        ui: &mut Ui,
        session: &ReviewSession,
        draft: &RuleDraft,
    ) -> Option<Command> {
        let current = draft.step().rule().effective_pattern().unwrap_or_default();
        let own_rule = Self::is_own_rule(draft);
        CollapsingHeader::new(texts().advanced_regex)
            .id_salt(("advanced_regex", own_rule))
            .default_open(own_rule)
            .show(ui, |ui| {
                let field = RegexField::new(&mut self.pattern, "pattern")
                    .hint(texts().enter_regex)
                    .wrapping()
                    .value_group(Self::value_group(draft))
                    .show(ui);
                focus_once_opened(ui, &mut self.focus_pattern, &field);
                if self.pattern == current {
                    return None;
                }
                ui.horizontal_wrapped(|ui| {
                    self.pattern_check
                        .show(ui, session, draft.step().kind(), &self.pattern);
                    let usable = self.pattern_check.is_valid();
                    let used = ui
                        .add_enabled(usable, Button::new(texts().use_regex))
                        .clicked();
                    if ui.button(texts().reset_text).clicked() {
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
        ui.label(texts().range).on_hover_text(texts().range_hint);
        let command = ui
            .horizontal(|ui| {
                let width = Self::NUMBER_FIELD_WIDTH;
                ui.add(TextEdit::singleline(&mut self.range_min).desired_width(width));
                ui.label("–");
                ui.add(TextEdit::singleline(&mut self.range_max).desired_width(width));
                let typed = self.typed_range();
                let set = Button::new(texts().set);
                let mut command = ui
                    .add_enabled(typed.is_some(), set)
                    .clicked()
                    .then_some(Command::SetRange(typed));
                if ui.button(texts().suggest).clicked() {
                    self.suggest_range(session);
                }
                let remove = Button::new(texts().remove);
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
        ui.label(texts().on_multiple)
            .on_hover_text(texts().on_multiple_hint);
        let mut mode = extraction.on_multiple;
        ComboBox::from_id_salt("on_multiple")
            .selected_text(texts().on_multiple_mode(mode))
            .show_ui(ui, |ui| {
                for option in OnMultiple::ALL {
                    ui.selectable_value(&mut mode, option, texts().on_multiple_mode(option));
                }
            });
        ui.end_row();
        (mode != extraction.on_multiple).then_some(Command::SetOnMultiple(mode))
    }

    fn missing_value_row(&mut self, ui: &mut Ui, extraction: &ValueExtraction) -> Option<Command> {
        ui.label(texts().missing_value)
            .on_hover_text(texts().missing_value_hint);
        let command = ui
            .horizontal(|ui| {
                let field = ui.text_edit_singleline(&mut self.missing_value);
                let changed = self.missing_value != extraction.missing_value;
                let set = ui.add_enabled(changed, Button::new(texts().set)).clicked();
                (changed && (set || entered(&field, ui)))
                    .then(|| Command::SetMissingValue(self.missing_value.clone()))
            })
            .inner;
        ui.end_row();
        command
    }

    fn typed_range(&self) -> Option<ValueRange> {
        Some(ValueRange::between(
            ValueRange::parse_number(&self.range_min)?,
            ValueRange::parse_number(&self.range_max)?,
        ))
    }

    fn suggest_range(&mut self, session: &ReviewSession) {
        if let Ok(Some(range)) = session.suggested_range() {
            self.range_min = range.min.to_string();
            self.range_max = range.max.to_string();
        }
    }

    fn vocabulary_section(&mut self, ui: &mut Ui) -> Option<Command> {
        ui.strong(texts().vocabulary)
            .on_hover_text(texts().vocabulary_hint);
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

    fn corrections_section(&mut self, ui: &mut Ui) -> Option<Command> {
        ui.strong(texts().corrections)
            .on_hover_text(texts().corrections_hint);
        let mut toggled = false;
        Grid::new("corrections").show(ui, |ui| {
            for (index, entry) in self.corrections.iter_mut().enumerate() {
                let correction = &entry.correction;
                let label = format!(
                    "{} {} {} ({})",
                    correction.written,
                    texts().read_as,
                    correction.value,
                    correction.rows
                );
                toggled |= ui.checkbox(&mut entry.kept, label).changed();
                if (index + 1) % Self::VOCABULARY_COLUMNS == 0 {
                    ui.end_row();
                }
            }
        });
        ui.add_space(Self::SECTION_SPACING);
        toggled.then(|| {
            let kept = self
                .corrections
                .iter()
                .filter(|entry| entry.kept)
                .map(|entry| entry.correction.written.clone())
                .collect();
            Command::KeepCorrections(kept)
        })
    }

    fn alternatives_section(ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let alternatives = session.alternatives();
        if alternatives.is_empty() {
            return None;
        }
        ui.add_space(Self::SECTION_SPACING);
        ui.strong(texts().alternatives);
        for alternative in alternatives {
            ui.monospace(&alternative.candidate.display);
        }
        ui.button(texts().next_alternative)
            .clicked()
            .then_some(Command::NextAlternative)
    }
}
