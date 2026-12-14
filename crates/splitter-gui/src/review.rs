use crate::app::Transition;
use crate::dialogs::{ApplyDialog, EvaluationDialog, ManualRuleDialog};
use crate::messages;
use crate::proposal_view::ProposalEditor;
use crate::start::OpenedCsv;
use crate::widgets::{PreviewTable, StatusLine, entered, percent, shortened, value_counts};
use eframe::egui::{
    Align, Button, CentralPanel, Context, Grid, Key, Layout, Modifiers, Panel, RichText,
    ScrollArea, TextEdit, Ui,
};
use splitter_core::{
    OnMultiple, Preview, ResidualHint, ResidualSummary, ReviewSession, StepKind, ValueRange,
};
use std::path::{Path, PathBuf};

pub enum Command {
    Accept(String),
    Ignore,
    HardDecline,
    SoftDecline,
    Skip,
    Undo,
    NameResidual(String),
    AddManual {
        kind: StepKind,
        column: String,
        pattern: String,
    },
    EditPattern(String),
    SetUnless(String),
    SetRange(Option<ValueRange>),
    SetOnMultiple(OnMultiple),
    SetMissingValue(String),
    KeepValues(Vec<String>),
    DiscardEdits,
    NextAlternative,
}

impl Command {
    fn execute(self, session: &mut ReviewSession) -> splitter_core::Result<()> {
        match self {
            Self::Accept(column) => session.accept(&column).map(drop),
            Self::Ignore => session.ignore().map(drop),
            Self::HardDecline => session.hard_decline(),
            Self::SoftDecline => session.soft_decline(),
            Self::Skip => session.skip(),
            Self::Undo => session.undo(),
            Self::NameResidual(column) => session.name_residual(&column),
            Self::AddManual {
                kind,
                column,
                pattern,
            } => session.add_manual(kind, &column, &pattern).map(drop),
            Self::EditPattern(pattern) => session.edit_pattern(&pattern),
            Self::SetUnless(unless) => session.set_unless(Some(&unless)),
            Self::SetRange(range) => session.set_range(range),
            Self::SetOnMultiple(mode) => session.set_on_multiple(mode),
            Self::SetMissingValue(value) => session.set_missing_value(&value),
            Self::KeepValues(values) => session.keep_values(&values),
            Self::DiscardEdits => session.discard_edits(),
            Self::NextAlternative => session.next_alternative(),
        }
    }
}

struct SessionView {
    editor: Option<ProposalEditor>,
    preview: Option<Preview>,
    residual: ResidualSummary,
    residual_if_accepted: Option<f64>,
    hint: Option<ResidualHint>,
    residual_name: String,
}

impl SessionView {
    const PREVIEW_ROWS: usize = 20;

    fn of(session: &ReviewSession) -> Self {
        Self {
            editor: ProposalEditor::for_current(session),
            preview: session.preview(Self::PREVIEW_ROWS).ok(),
            residual: session.residual_summary(),
            residual_if_accepted: session.residual_share_if_accepted(),
            hint: session.residual_hint(),
            residual_name: session.recipe().output.residual_column.clone(),
        }
    }
}

pub struct FinishedReview {
    pub opened: OpenedCsv,
    pub summary: anyhow::Result<String>,
}

pub struct ReviewScreen {
    session: ReviewSession,
    opened: OpenedCsv,
    recipe_path: PathBuf,
    view: SessionView,
    column_name: String,
    manual_rule: Option<ManualRuleDialog>,
    apply: Option<ApplyDialog>,
    evaluation: Option<EvaluationDialog>,
    status: StatusLine,
    finish_requested: bool,
}

impl ReviewScreen {
    const RECIPE_PANEL_WIDTH: f32 = 360.0;
    const PREVIEW_HEIGHT: f32 = 240.0;
    const STEP_PATTERN_CHARS: usize = 40;
    const LEFTOVERS_SHOWN: usize = 12;
    const COLUMN_NAME_WIDTH: f32 = 220.0;

    pub fn new(session: ReviewSession, opened: OpenedCsv, recipe_path: PathBuf) -> Self {
        let mut status = StatusLine::default();
        if opened.workspace.project().is_none() {
            status.info(messages::NO_DECISION_LOG);
        }
        Self {
            view: SessionView::of(&session),
            session,
            opened,
            recipe_path,
            column_name: String::new(),
            manual_rule: None,
            apply: None,
            evaluation: None,
            status,
            finish_requested: false,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Transition> {
        let mut command = Panel::top("review_header")
            .show(ui, |ui| self.header(ui))
            .inner;
        command = command.or(Panel::right("recipe")
            .resizable(true)
            .default_size(Self::RECIPE_PANEL_WIDTH)
            .show(ui, |ui| self.recipe_panel(ui))
            .inner);
        Panel::bottom("preview")
            .resizable(true)
            .default_size(Self::PREVIEW_HEIGHT)
            .show(ui, |ui| self.preview_panel(ui));
        command = command.or(Panel::bottom("decisions")
            .show(ui, |ui| self.decision_bar(ui))
            .inner);
        command = command.or(CentralPanel::default()
            .show(ui, |ui| self.proposal_area(ui))
            .inner);
        command = command.or(self.dialogs(ui.ctx()));
        command = command.or(self.shortcut(ui));
        if let Some(command) = command {
            self.run(command);
        }
        self.finish_requested.then_some(Transition::FinishReview)
    }

    pub fn finish(self) -> FinishedReview {
        let decisions = self.session.decisions();
        let log_path = self.session.log().path().map(Path::to_path_buf);
        let recipe_path = self.recipe_path;
        let summary = self.session.finish().and_then(|recipe| {
            recipe.save(&recipe_path)?;
            let mut summary = format!(
                "{} {}: {} {}, {} {}.",
                messages::RECIPE_SAVED,
                recipe_path.display(),
                recipe.steps.len(),
                messages::STEPS,
                decisions,
                messages::DECISIONS
            );
            if let Some(log_path) = log_path {
                summary.push_str(&format!(
                    " {} {}",
                    messages::DECISION_LOG,
                    log_path.display()
                ));
            }
            Ok(summary)
        });
        FinishedReview {
            opened: self.opened,
            summary: summary.map_err(Into::into),
        }
    }

    fn run(&mut self, command: Command) {
        let adds_manual_rule = matches!(command, Command::AddManual { .. });
        let decisions_before = self.session.decisions();
        match command.execute(&mut self.session) {
            Ok(()) => {
                self.status.clear();
                if adds_manual_rule {
                    self.manual_rule = None;
                }
            }
            Err(error) => self.status.error(error),
        }
        if self.session.decisions() != decisions_before {
            self.column_name.clear();
            let saved = self.session.recipe().save(&self.recipe_path);
            self.status.report(saved);
        }
        self.view = SessionView::of(&self.session);
    }

    fn header(&mut self, ui: &mut Ui) -> Option<Command> {
        let mut command = None;
        ui.horizontal(|ui| {
            ui.heading(self.session.input().file_name.as_str());
            ui.label(format!(
                "{} '{}'",
                messages::COLUMN,
                self.session.recipe().input.column
            ));
            ui.weak(self.recipe_path.display().to_string());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(messages::FINISH)
                    .on_hover_text(messages::FINISH_HINT)
                    .clicked()
                {
                    self.finish_requested = true;
                }
                if ui.button(messages::TEST_GOLD).clicked() {
                    let gold = self.opened.gold_file();
                    self.evaluation
                        .get_or_insert_with(|| EvaluationDialog::new(gold));
                }
                if ui.button(messages::APPLY).clicked() {
                    let opened = &self.opened;
                    let output = opened
                        .workspace
                        .default_output(self.session.recipe(), &opened.source);
                    self.apply.get_or_insert_with(|| ApplyDialog::new(&output));
                }
                if ui.button(messages::MANUAL_RULE).clicked() {
                    self.manual_rule
                        .get_or_insert_with(ManualRuleDialog::default);
                }
                let undo = Button::new(messages::UNDO);
                if ui
                    .add_enabled(self.session.can_undo(), undo)
                    .on_hover_text(messages::UNDO_HINT)
                    .clicked()
                {
                    command = Some(Command::Undo);
                }
            });
        });
        self.status.show(ui);
        command
    }

    fn recipe_panel(&mut self, ui: &mut Ui) -> Option<Command> {
        ScrollArea::vertical()
            .show(ui, |ui| {
                self.steps_section(ui);
                ui.separator();
                self.residual_section(ui)
            })
            .inner
    }

    fn steps_section(&self, ui: &mut Ui) {
        let recipe = self.session.recipe();
        ui.heading(messages::RECIPE);
        ui.label(format!(
            "{} · {} {} · {} {}",
            recipe.name,
            recipe.steps.len(),
            messages::STEPS,
            self.session.decisions(),
            messages::DECISIONS
        ));
        if recipe.steps.is_empty() {
            ui.weak(messages::NO_STEPS);
            return;
        }
        Grid::new("recipe_steps").striped(true).show(ui, |ui| {
            for (_, step) in recipe.ordered_steps() {
                ui.strong(step.output_column().unwrap_or(messages::NOISE));
                ui.weak(step.kind().label());
                let pattern = step.rule().describe();
                ui.monospace(shortened(&pattern, Self::STEP_PATTERN_CHARS))
                    .on_hover_text(pattern);
                ui.end_row();
            }
        });
    }

    fn residual_section(&mut self, ui: &mut Ui) -> Option<Command> {
        let view = &mut self.view;
        ui.heading(messages::RESIDUAL);
        let mut share = format!(
            "{} {}",
            percent(view.residual.non_empty_share),
            messages::OF_ROWS_NON_EMPTY
        );
        if let Some(if_accepted) = view.residual_if_accepted {
            share.push_str(&format!(
                ", {} {}",
                percent(if_accepted),
                messages::IF_ACCEPTED
            ));
        }
        ui.label(share);
        ui.label(format!(
            "{}: {}",
            messages::LEFTOVERS,
            value_counts(&view.residual.top_tokens, Self::LEFTOVERS_SHOWN)
        ));
        if let Some(hint) = &view.hint {
            let text = format!(
                "{} ({} {}, {} \"{}\")",
                messages::HINT_RESIDUAL,
                percent(hint.non_empty_share),
                messages::OF_ROWS,
                messages::FOR_EXAMPLE,
                hint.examples.join("\", \"")
            );
            ui.colored_label(ui.visuals().warn_fg_color, text);
        }
        ui.label(messages::RESIDUAL_COLUMN)
            .on_hover_text(messages::RESIDUAL_COLUMN_HINT);
        ui.horizontal(|ui| {
            let field = ui.text_edit_singleline(&mut view.residual_name);
            let rename = ui.button(messages::RENAME).clicked() || entered(&field, ui);
            rename.then(|| Command::NameResidual(view.residual_name.clone()))
        })
        .inner
    }

    fn preview_panel(&self, ui: &mut Ui) {
        ui.strong(messages::PREVIEW);
        match &self.view.preview {
            Some(preview) => PreviewTable(preview).show(ui),
            None => {
                ui.weak(messages::NO_PREVIEW);
            }
        }
    }

    fn decision_bar(&mut self, ui: &mut Ui) -> Option<Command> {
        let has_proposal = self.session.current().is_some();
        ui.add_enabled_ui(has_proposal, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(messages::COLUMN_NAME);
                let field = ui.add(
                    TextEdit::singleline(&mut self.column_name)
                        .hint_text(messages::COLUMN_NAME_HINT)
                        .desired_width(Self::COLUMN_NAME_WIDTH),
                );
                let named = !self.column_name.trim().is_empty();
                let accept = ui
                    .add_enabled(named, Button::new(RichText::new(messages::ACCEPT).strong()))
                    .on_hover_text(messages::ACCEPT_HINT)
                    .clicked();
                let mut decision = (accept || (named && entered(&field, ui)))
                    .then(|| Command::Accept(self.column_name.clone()));
                ui.separator();
                let alternatives = [
                    (messages::IGNORE, messages::IGNORE_HINT, Command::Ignore),
                    (
                        messages::HARD_DECLINE,
                        messages::HARD_DECLINE_HINT,
                        Command::HardDecline,
                    ),
                    (
                        messages::SOFT_DECLINE,
                        messages::SOFT_DECLINE_HINT,
                        Command::SoftDecline,
                    ),
                    (messages::SKIP, messages::SKIP_HINT, Command::Skip),
                ];
                for (label, hint, command) in alternatives {
                    if ui.button(label).on_hover_text(hint).clicked() {
                        decision = Some(command);
                    }
                }
                decision
            })
            .inner
        })
        .inner
    }

    fn proposal_area(&mut self, ui: &mut Ui) -> Option<Command> {
        ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| match &mut self.view.editor {
                Some(editor) => editor.show(ui, &self.session),
                None => {
                    ui.heading(messages::NO_MORE_PROPOSALS);
                    ui.label(messages::NO_MORE_PROPOSALS_HINT);
                    None
                }
            })
            .inner
    }

    fn dialogs(&mut self, context: &Context) -> Option<Command> {
        if let Some(dialog) = &mut self.apply {
            dialog.show(context, &self.opened, self.session.recipe());
        }
        self.apply.take_if(|dialog| !dialog.is_open());
        if let Some(dialog) = &mut self.evaluation {
            dialog.show(context, &self.opened.workspace, self.session.recipe());
        }
        self.evaluation.take_if(|dialog| !dialog.is_open());
        let command = self
            .manual_rule
            .as_mut()
            .and_then(|dialog| dialog.show(context, &self.session));
        self.manual_rule.take_if(|dialog| !dialog.is_open());
        command
    }

    fn shortcut(&self, ui: &mut Ui) -> Option<Command> {
        let typing = ui.ctx().egui_wants_keyboard_input();
        let undo = !typing && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Z));
        (undo && self.session.can_undo()).then_some(Command::Undo)
    }
}
