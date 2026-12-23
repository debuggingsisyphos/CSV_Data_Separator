use crate::app::Transition;
use crate::column_browser::ColumnBrowser;
use crate::decision_bar::DecisionBar;
use crate::file_checks::FileChecks;
use crate::file_dialog::FileChoice;
use crate::file_screen::FileScreen;
use crate::language::{Layer, Template, texts};
use crate::notices::{Offer, Remedy, StatusLine, Toast};
use crate::pages::{ApplyPage, TestPage};
use crate::proposal_view::{ProposalEditor, ProposalSummary};
use crate::recipe_choice::RecipeChoice;
use crate::rule_editor::{ColumnPreparation, EditorOutcome};
use crate::todo_list::TodoList;
use crate::tutorial::{Moment, Tutorial};
use crate::widgets::{LayerRail, StepBar, StepMove, VALUE_SEPARATOR, file_name, path_label};
use eframe::egui::{
    Align, Align2, Button, CentralPanel, Context, Key, Layout, Modifiers, Panel, RichText,
    TextWrapMode, Ui, Window,
};
use splitter_core::{
    ColumnChange, Fix, OnMultiple, ProposalId, ReviewSession, RuleDraft, StepId, StepKind,
    ValueRange,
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
    StartOwnRule,
    EditStep(StepId),
    CloseRule,
    SetKind(StepKind),
    ReadFrom(String),
    EditPattern(String),
    SetUnless(String),
    SetRange(Option<ValueRange>),
    SetOnMultiple(OnMultiple),
    SetMissingValue(String),
    KeepValues(Vec<String>),
    KeepCorrections(Vec<String>),
    DiscardEdits,
    NextAlternative,
    Focus(ProposalId),
    RemoveStep(StepId),
    SearchIn(StepId),
    StopSearchingIn(StepId),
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
            Self::StartOwnRule => session.start_manual_rule(StepKind::ExtractValue),
            Self::EditStep(id) => session.edit_step(&id),
            Self::CloseRule => session.close_rule(),
            Self::SetKind(kind) => session.set_kind(kind),
            Self::ReadFrom(column) => session.read_from(&column),
            Self::EditPattern(pattern) => session.edit_pattern(&pattern),
            Self::SetUnless(unless) => session.set_unless(Some(&unless)),
            Self::SetRange(range) => session.set_range(range),
            Self::SetOnMultiple(mode) => session.set_on_multiple(mode),
            Self::SetMissingValue(value) => session.set_missing_value(&value),
            Self::KeepValues(values) => session.keep_values(&values),
            Self::KeepCorrections(written) => session.keep_corrections(&written),
            Self::DiscardEdits => session.discard_edits(),
            Self::NextAlternative => session.next_alternative(),
            Self::Focus(id) => session.focus(&id),
            Self::RemoveStep(id) => session.remove_step(&id),
            Self::SearchIn(id) => session.search_in(&id),
            Self::StopSearchingIn(id) => session.stop_searching_in(&id),
        }
    }

    fn moment(&self, session: &ReviewSession) -> Option<Moment> {
        match self {
            Self::Accept(column) => {
                let suggested = session.current().and_then(RuleDraft::suggested_name);
                Some(Moment::Accepted {
                    renamed: suggested != Some(column.as_str()),
                })
            }
            Self::Ignore | Self::SoftDecline | Self::HardDecline => Some(Moment::Declined),
            Self::Undo => Some(Moment::Undone),
            _ => None,
        }
    }

    fn announcement(&self, session: &ReviewSession) -> Option<String> {
        let draft = session.current();
        let current = draft.map(RuleDraft::display).unwrap_or_default();
        let changes_step = draft.and_then(RuleDraft::edited_step).is_some();
        match self {
            Self::Accept(column) if changes_step => {
                Some(format!("{} '{column}'", texts().changed_step))
            }
            Self::Accept(column) => Some(format!("{} '{column}'", texts().added_column)),
            Self::Ignore => Some(format!("'{current}' {}", texts().ignored_as_noise)),
            Self::SoftDecline => Some(format!("'{current}' {}", texts().declined_for_now)),
            Self::HardDecline => Some(format!("'{current}' {}", texts().declined_for_good)),
            Self::NameResidual(column) => Some(format!("{} '{column}'", texts().residual_renamed)),
            Self::RemoveStep(id) => session.recipe().steps.get(id).map(|step| {
                let name = step.output_column().unwrap_or(texts().noise);
                format!("{} '{name}'", texts().removed_step)
            }),
            Self::SearchIn(id) => Self::column_named_in(&texts().links.searching_in, session, id),
            Self::StopSearchingIn(id) => {
                Self::column_named_in(&texts().links.no_longer_searching_in, session, id)
            }
            Self::Undo => Some(texts().undone.to_string()),
            _ => None,
        }
    }

    fn column_named_in(says: &Template, session: &ReviewSession, id: &StepId) -> Option<String> {
        let column = session.recipe().steps.get(id)?.output_column()?;
        Some(says.fill(&[&column]))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Review,
    Test,
    Apply,
}

impl Tab {
    const ALL: [Self; 3] = [Self::Review, Self::Test, Self::Apply];

    fn label(self) -> &'static str {
        match self {
            Self::Review => texts().review_tab,
            Self::Test => texts().test_tab,
            Self::Apply => texts().apply_tab,
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Review => texts().review_tab_hint,
            Self::Test => texts().test_intro,
            Self::Apply => texts().apply_hint,
        }
    }
}

struct SessionView {
    editor: Option<ProposalEditor>,
    /// The columns that read from the changed rule and would get other values.
    changed_readers: Vec<ColumnChange>,
}

impl SessionView {
    fn of(session: &ReviewSession) -> Self {
        Self {
            editor: ProposalEditor::for_current(session),
            changed_readers: session.changed_readers().unwrap_or_default(),
        }
    }
}

/// Where to go when leaving a review.
#[derive(Clone, Copy)]
pub enum Leave {
    ColumnDone,
    BackToColumns,
    EndPractice,
}

pub struct FinishedReview {
    pub file: FileChecks,
    pub column: String,
    pub recipe_path: PathBuf,
    pub summary: anyhow::Result<String>,
}

pub struct ReviewScreen {
    session: ReviewSession,
    file: FileChecks,
    recipe_path: PathBuf,
    tab: Tab,
    view: SessionView,
    column: ColumnBrowser,
    todo: TodoList,
    decision_bar: DecisionBar,
    preparing: Option<ColumnPreparation>,
    choosing_recipe: bool,
    apply: ApplyPage,
    test: TestPage,
    toast: Option<Toast>,
    status: StatusLine,
    tutorial: Option<Tutorial>,
    leave: Option<Leave>,
}

impl ReviewScreen {
    const TODO_PANEL_WIDTH: f32 = 340.0;
    const SECTION_SPACING: f32 = 8.0;
    const UNDO_KEY: Key = Key::U;

    pub fn new(session: ReviewSession, file: FileChecks, recipe_path: PathBuf) -> Self {
        let mut decision_bar = DecisionBar::default();
        decision_bar.follow(&session);
        let opened = &file.opened;
        let output = opened
            .workspace
            .default_output(std::slice::from_ref(session.recipe()), &opened.source);
        Self {
            view: SessionView::of(&session),
            column: ColumnBrowser::of(&session),
            todo: TodoList::new(&session),
            apply: ApplyPage::new(&output, &opened.workspace),
            test: TestPage::new(opened.gold_file()),
            session,
            file,
            recipe_path,
            tab: Tab::Review,
            decision_bar,
            preparing: None,
            choosing_recipe: false,
            toast: None,
            status: StatusLine::default(),
            tutorial: None,
            leave: None,
        }
    }

    pub fn practising(mut self) -> Self {
        self.tutorial = Some(Tutorial::default());
        self
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Transition> {
        let mut command = Panel::top("review_header")
            .show(ui, |ui| self.header(ui))
            .inner;
        self.practice_strip(ui);
        if let Some(leave) = self.step_bar().show(ui) {
            self.leave_by(leave);
        }
        self.layer_rail(ui);
        match self.tab {
            Tab::Review => command = command.or(self.review_tab(ui)),
            Tab::Test => {
                CentralPanel::default().show(ui, |ui| {
                    let recipe = self.session.recipe();
                    self.test.show(ui, &self.file.opened.workspace, recipe);
                });
            }
            Tab::Apply => {
                CentralPanel::default().show(ui, |ui| {
                    let recipes = std::slice::from_ref(self.session.recipe());
                    self.apply.show(ui, &self.file.opened, recipes);
                });
            }
        }
        self.preparation(ui.ctx());
        self.recipe_window(ui.ctx());
        command = command.or(self.dialogs(ui.ctx()));
        command = command.or(self.toast(ui.ctx()));
        command = command.or(self.shortcut(ui));
        if let Some(command) = command {
            self.run(command);
        }
        if self.todo.shows_step() {
            self.observe(&Moment::StepOpened);
        }
        self.leave.map(Transition::Leave)
    }

    fn layer_rail(&mut self, ui: &mut Ui) {
        let rail = LayerRail::at(Layer::Values)
            .detail(Layer::File, file_name(&self.file.opened.path))
            .detail(Layer::Column, self.session.recipe().input.column.clone())
            .detail(
                Layer::Values,
                texts().steps.of(self.session.recipe().steps.len()),
            );
        let passed = rail.show(ui);
        if passed.is_some() && self.tutorial.is_none() {
            self.leave_saved(Leave::BackToColumns);
        }
    }

    /// Back to the columns, or the column done; in practice only the end of the practice.
    fn step_bar(&self) -> StepBar<Leave> {
        let open = self.session.open_proposals().count();
        let open_note = match open {
            0 => texts().nothing_open.to_string(),
            _ => texts().open_proposals.of(open),
        };
        let steps = texts().steps.of(self.session.recipe().steps.len());
        let proposal_open = self.session.current().is_some();
        let bar = StepBar::new(format!("{open_note}{VALUE_SEPARATOR}{steps}"))
            .forward_key_used_by_page(self.tab == Tab::Review && proposal_open)
            .listening(!self.has_dialog_open());
        if let Some(tutorial) = &self.tutorial {
            let end = StepMove::new(texts().end_practice, Leave::EndPractice)
                .hint(texts().end_practice_hint)
                .recommended(tutorial.is_done());
            return bar.primary(end);
        }
        let column = &self.session.recipe().input.column;
        let (done, done_hint) = if self.file.has_next_column_besides(column) {
            (texts().column_done, texts().column_done_hint)
        } else {
            (texts().column_done_last, texts().column_done_last_hint)
        };
        let finished = !proposal_open || self.session.recipe().has_named_residual();
        bar.back(
            StepMove::new(texts().back_to_columns, Leave::BackToColumns)
                .hint(texts().back_to_columns_hint),
        )
        .primary(
            StepMove::new(done, Leave::ColumnDone)
                .hint(done_hint)
                .recommended(finished),
        )
    }

    fn leave_by(&mut self, leave: Leave) {
        match leave {
            Leave::EndPractice => self.leave = Some(leave),
            Leave::ColumnDone | Leave::BackToColumns => self.leave_saved(leave),
        }
    }

    fn has_dialog_open(&self) -> bool {
        self.preparing.is_some() || self.choosing_recipe || self.decision_bar.is_confirming()
    }

    /// The rule editor for the column; a rule added reads the file again and restarts the
    /// review on the prepared values with the recipe as it stands.
    fn preparation(&mut self, context: &Context) {
        let Some(outcome) = self
            .preparing
            .as_mut()
            .and_then(|preparing| preparing.show(context))
        else {
            return;
        };
        self.preparing = None;
        let EditorOutcome::Done(rule, _) = outcome else {
            return;
        };
        let rules = [rule];
        let restarted = self
            .file
            .prepare_further(&rules)
            .and_then(|_| self.file.session_with(self.session.recipe().clone()));
        if let Some(session) = self.status.report(restarted) {
            self.go_on_with(session);
            self.status.info(FileScreen::rules_added(&rules));
        }
    }

    /// Shows another review in the place of this one, with nothing of the old one left open.
    fn go_on_with(&mut self, session: ReviewSession) {
        self.decision_bar.clear();
        self.decision_bar.follow(&session);
        self.view = SessionView::of(&session);
        self.column = ColumnBrowser::of(&session);
        self.todo = TodoList::new(&session);
        self.session = session;
    }

    /// The choice of another recipe for the column; this one is saved after every decision, so
    /// nothing is lost by changing over.
    fn recipe_window(&mut self, context: &Context) {
        if !self.choosing_recipe {
            return;
        }
        let mut open = true;
        Window::new(texts().change_recipe)
            .open(&mut open)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(context.content_rect().center())
            .collapsible(false)
            .resizable(false)
            .show(context, |ui| {
                RecipeChoice {
                    checks: &mut self.file,
                    status: &mut self.status,
                }
                .show(ui);
            });
        let chosen = self
            .file
            .recipe()
            .map(|check| check.path.clone())
            .filter(|path| *path != self.recipe_path);
        self.choosing_recipe = open && chosen.is_none();
        if chosen.is_none() {
            return;
        }
        let started = self.file.start_review();
        if let Some((session, recipe_path)) = self.status.report(started) {
            self.recipe_path = recipe_path;
            self.toast = None;
            self.go_on_with(session);
        } else {
            self.file.choose_recipe(self.recipe_path.clone());
        }
    }

    fn practice_strip(&mut self, ui: &mut Ui) {
        let Some(tutorial) = &mut self.tutorial else {
            return;
        };
        Panel::top("practice").show(ui, |ui| {
            ui.add_space(Self::SECTION_SPACING);
            tutorial.show(ui);
            ui.add_space(Self::SECTION_SPACING);
        });
    }

    fn observe(&mut self, moment: &Moment) {
        if let Some(tutorial) = &mut self.tutorial {
            tutorial.observe(moment);
        }
    }

    pub fn finish(self) -> FinishedReview {
        let decisions = self.session.decisions();
        let log_path = self.session.log().path().map(Path::to_path_buf);
        let recipe_path = self.recipe_path;
        let column = self.session.recipe().input.column.clone();
        let summary = self.session.finish().and_then(|recipe| {
            recipe.save(&recipe_path)?;
            let mut summary = format!(
                "{} {}: {}, {}.",
                texts().recipe_saved,
                recipe_path.display(),
                texts().steps.of(recipe.steps.len()),
                texts().decisions.of(decisions)
            );
            if let Some(log_path) = log_path {
                summary.push_str(&format!(" {} {}", texts().decision_log, log_path.display()));
            }
            Ok(summary)
        });
        FinishedReview {
            file: self.file,
            column,
            recipe_path,
            summary: summary.map_err(Into::into),
        }
    }

    fn run(&mut self, command: Command) {
        let undoable = !matches!(command, Command::Undo);
        let announcement = command.announcement(&self.session);
        let moment = command.moment(&self.session);
        let decisions_before = self.session.decisions();
        match command.execute(&mut self.session) {
            Ok(()) => {
                self.status.clear();
                if let Some(moment) = moment {
                    self.observe(&moment);
                }
                self.toast = announcement.map(|text| Toast::new(text, undoable));
            }
            Err(error) => self.status.error(error),
        }
        let decided = self.session.decisions() != decisions_before;
        if decided {
            self.decision_bar.clear();
            self.save_recipe();
        }
        self.decision_bar.follow(&self.session);
        self.todo.refresh(&self.session, decided);
        self.view = SessionView::of(&self.session);
        self.column.follow(&self.session);
    }

    /// Saves the recipe after every decision; when that fails it stays in memory, and the
    /// problem's card offers to try again or to save it elsewhere.
    fn save_recipe(&mut self) -> bool {
        let saved = self.session.recipe().save(&self.recipe_path);
        let saved = self.status.report(saved).is_some();
        if saved {
            self.status.clear();
        }
        saved
    }

    fn leave_saved(&mut self, leave: Leave) {
        if self.save_recipe() {
            self.leave = Some(leave);
        }
    }

    fn header(&mut self, ui: &mut Ui) -> Option<Command> {
        self.identity_row(ui);
        let command = self.tab_row(ui);
        let offers = [
            Offer::Act(Fix::Retry),
            Offer::ChooseFile(Fix::ChooseOtherFile, FileChoice::SaveRecipe),
        ];
        match self.status.show_offering(ui, &offers) {
            Some(Remedy::Act(_)) => {
                self.save_recipe();
            }
            Some(Remedy::FileChosen(path)) => {
                self.recipe_path = path;
                self.save_recipe();
            }
            None => {}
        }
        command
    }

    /// The file, column and recipe, shortened where the window is narrow.
    fn identity_row(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
            self.identity(ui);
        });
    }

    fn identity(&mut self, ui: &mut Ui) {
        ui.heading(self.session.input().file_name.as_str())
            .on_hover_text(self.file.opened.path.display().to_string());
        ui.label(format!(
            "{} '{}'",
            texts().lowercase_column,
            self.session.recipe().input.column
        ));
        ui.weak(texts().recipe_file);
        path_label(ui, &self.recipe_path);
        if self.tutorial.is_none()
            && ui
                .link(texts().change_recipe)
                .on_hover_text(texts().change_recipe_hint)
                .clicked()
        {
            self.choosing_recipe = true;
        }
        if self.file.opened.workspace.project().is_none() {
            ui.weak(texts().without_decision_log)
                .on_hover_text(texts().no_decision_log);
        }
    }

    fn tab_row(&mut self, ui: &mut Ui) -> Option<Command> {
        let mut command = None;
        ui.horizontal(|ui| {
            for tab in Tab::ALL {
                let chosen = ui
                    .selectable_label(self.tab == tab, RichText::new(tab.label()).strong())
                    .on_hover_text(tab.hint())
                    .clicked();
                if chosen && self.tab != tab {
                    self.open_tab(tab);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let says = &texts().reading;
                if self.tutorial.is_none()
                    && ui
                        .button(says.prepare_column)
                        .on_hover_text(says.prepare_column_hint)
                        .clicked()
                {
                    let column = &self.session.recipe().input.column;
                    self.preparing = Some(ColumnPreparation::open(&self.file.opened, column));
                }
                if self.tab == Tab::Review
                    && ui
                        .button(texts().manual_rule)
                        .on_hover_text(texts().manual_rule_hint)
                        .clicked()
                {
                    command = Some(Command::StartOwnRule);
                }
                let undo = Button::new(texts().undo).shortcut_text(Self::UNDO_KEY.name());
                if ui
                    .add_enabled(self.session.can_undo(), undo)
                    .on_hover_text(texts().undo_hint)
                    .clicked()
                {
                    command = Some(Command::Undo);
                }
            });
        });
        command
    }

    fn open_tab(&mut self, tab: Tab) {
        if tab == Tab::Apply {
            let opened = &self.file.opened;
            let output = opened
                .workspace
                .default_output(std::slice::from_ref(self.session.recipe()), &opened.source);
            self.apply.retarget(&output);
        }
        if tab == Tab::Test {
            self.observe(&Moment::TestOpened);
        }
        self.tab = tab;
    }

    fn review_tab(&mut self, ui: &mut Ui) -> Option<Command> {
        let mut command = Panel::left("todo")
            .resizable(true)
            .default_size(Self::TODO_PANEL_WIDTH)
            .show(ui, |ui| self.todo.show(ui, &self.session))
            .inner;
        command = command.or(Panel::top("proposal")
            .show(ui, |ui| self.proposal_panel(ui))
            .inner);
        CentralPanel::default().show(ui, |ui| self.preview_area(ui));
        command
    }

    fn proposal_panel(&mut self, ui: &mut Ui) -> Option<Command> {
        ui.add_space(Self::SECTION_SPACING);
        let (Some(draft), Some(editor)) = (self.session.current(), &mut self.view.editor) else {
            ui.heading(texts().no_more_proposals);
            ui.label(texts().no_more_proposals_hint);
            ui.add_space(Self::SECTION_SPACING);
            return None;
        };
        ProposalSummary {
            session: &self.session,
            draft,
            changed_readers: &self.view.changed_readers,
        }
        .show(ui);
        ui.add_space(Self::SECTION_SPACING);
        let command = self.decision_bar.show(ui, &self.session);
        command.or(editor.show(ui, &self.session))
    }

    fn preview_area(&mut self, ui: &mut Ui) {
        let rule_column = self
            .session
            .current()
            .is_some_and(|draft| !draft.is_blank() && draft.kind().produces_column())
            .then(|| self.decision_bar.column_name().unwrap_or(texts().proposed));
        if self.column.show(ui, rule_column) {
            self.observe(&Moment::PreviewFiltered);
        }
    }

    fn dialogs(&mut self, context: &Context) -> Option<Command> {
        self.decision_bar.confirmation(context)
    }

    fn toast(&mut self, context: &Context) -> Option<Command> {
        let toast = self.toast.as_mut()?;
        let undo = toast.show(context);
        if toast.is_expired() {
            self.toast = None;
        }
        (undo && self.session.can_undo()).then_some(Command::Undo)
    }

    fn shortcut(&mut self, ui: &mut Ui) -> Option<Command> {
        if self.tab != Tab::Review || self.has_dialog_open() || ui.ctx().egui_wants_keyboard_input()
        {
            return None;
        }
        let undo = ui.input_mut(|input| {
            input.consume_key(Modifiers::COMMAND, Key::Z)
                || input.consume_key(Modifiers::NONE, Self::UNDO_KEY)
        });
        if undo {
            return self.session.can_undo().then_some(Command::Undo);
        }
        self.session.current()?;
        self.decision_bar.shortcut(ui, &self.session)
    }
}
