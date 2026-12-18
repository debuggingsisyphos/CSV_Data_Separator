use crate::app::Transition;
use crate::column_page::ColumnPage;
use crate::file_checks::{ColumnState, FileChecks, FileColumn, FileStage};
use crate::file_dialog::FileChoice;
use crate::graphics::{Mark, ShareBar};
use crate::language::{Layer, texts, visible};
use crate::notices::{Offer, Remedy, StatusLine};
use crate::opened_csv::{OpenedCsv, RecipeStatus};
use crate::pages::FileOutputPage;
use crate::review::{FinishedReview, Leave, ReviewScreen};
use crate::widgets::{LayerRail, StepBar, StepMove, VALUE_SEPARATOR, file_name, path_label};
use eframe::egui::{
    Button, CentralPanel, CollapsingHeader, ComboBox, Grid, KeyboardShortcut, Modifiers, Panel,
    RichText, ScrollArea, Ui,
};
use splitter_core::{
    CsvFolder, Fix, NormalizeOp, PreparationRule, RaggedRows, ReadingSettings, TextEncoding,
    Workspace,
};
use std::path::Path;
use std::time::Duration;

#[derive(Clone)]
enum Action {
    Back,
    Select(String),
    NextColumn,
    Keep(String),
    KeepAllFine,
    Reopen(String),
    Split,
    WriteOutput,
    ShowColumns,
    Accept,
    NextFile,
    Prepare(Vec<PreparationRule>),
}

/// One file's columns as a to-do list: each is judged from its profile and the suggestions, then
/// left as it is or split.
pub struct FileScreen {
    checks: FileChecks,
    output: Option<FileOutputPage>,
    status: StatusLine,
}

impl FileScreen {
    const LIST_WIDTH: f32 = 250.0;
    const VALUES_WIDTH: f32 = 380.0;
    const SECTION_SPACING: f32 = 12.0;
    const SUGGESTIONS_SHARE_OF_HEIGHT: f32 = 0.34;
    const READING_REPAINT: Duration = Duration::from_millis(100);
    const RECIPE_LIST_WIDTH: f32 = 360.0;
    const FORM_SPACING: [f32; 2] = [16.0, 10.0];
    const KEEP_SHORTCUT: KeyboardShortcut =
        KeyboardShortcut::new(Modifiers::NONE, ColumnPage::KEEP_KEY);
    const BREADCRUMB_SEPARATOR: &'static str = "›";

    pub fn new(mut checks: FileChecks) -> Self {
        checks.select_next();
        Self {
            checks,
            output: None,
            status: StatusLine::default(),
        }
    }

    /// The fixes a problem from opening a file can offer: they open it read another way.
    pub const OPENING_OFFERS: [Offer; 2] =
        [Offer::Act(Fix::ReadRepaired), Offer::ReadFromProposedRow];

    /// Opens a file; one with the same columns as an accepted file takes over its checks.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::opened(OpenedCsv::open(path)?)
    }

    /// Opens the file again, read as the chosen fix says; `None` for a fix that is no reading.
    pub fn reopen(path: &Path, fix: Fix) -> Option<anyhow::Result<Self>> {
        let opened = match fix {
            Fix::ReadRepaired => OpenedCsv::open_changed(path, |reading| {
                reading.with_encoding(TextEncoding::Utf8Twice)
            }),
            Fix::ReadFromHeaderRow(row) => {
                OpenedCsv::open_changed(path, |reading| reading.with_header_row(row))
            }
            _ => return None,
        };
        Some(opened.and_then(Self::opened))
    }

    pub fn opened(opened: OpenedCsv) -> anyhow::Result<Self> {
        let touched: Vec<String> = opened.reading_change.touched().cloned().collect();
        let mut checks = FileChecks::new(opened)?;
        let taken_over = checks.take_over_known();
        let mut screen = Self::new(checks);
        if let Some(Some(taken_over)) = screen.status.report(taken_over) {
            screen.status.info(taken_over.describe());
        }
        if !touched.is_empty() {
            let columns = touched.join(VALUE_SEPARATOR);
            screen
                .status
                .info(texts().columns_to_check_again.fill(&[&columns]));
        }
        if let Some(problem) = screen.checks.opened.source.encoding_problem() {
            screen.status.problem(problem);
        }
        Ok(screen)
    }

    pub fn path(&self) -> &Path {
        &self.checks.opened.path
    }

    pub fn reading(&self) -> &ReadingSettings {
        self.checks.opened.source.reading()
    }

    pub fn workspace(&self) -> &Workspace {
        &self.checks.opened.workspace
    }

    /// The columns something was decided about, which a new reading may undo.
    pub fn decided_columns(&self) -> Vec<String> {
        self.checks
            .columns()
            .iter()
            .filter(|column| column.verdict.is_some())
            .map(|column| column.name.clone())
            .collect()
    }

    pub fn checks_mut(&mut self) -> &mut FileChecks {
        &mut self.checks
    }

    /// Back from a review: the column is split with its recipe, finished or to be continued.
    pub fn after(finished: FinishedReview, leave: Leave) -> Self {
        let done = matches!(leave, Leave::ColumnDone);
        let mut checks = finished.file;
        let recorded = checks.reviewed(&finished.column, &finished.recipe_path, done);
        let mut screen = Self::new(checks);
        if !done {
            screen.checks.choose(&finished.column);
        }
        if let Some(summary) = screen.status.report(finished.summary) {
            screen.status.info(summary);
        }
        screen.status.report(recorded);
        screen
    }

    /// Starts the review of the selected column.
    pub fn split(mut self: Box<Self>) -> Result<ReviewScreen, Box<Self>> {
        let prepared = self
            .checks
            .selected()
            .and_then(|column| column.inspection.as_ref())
            .map(|inspection| inspection.prepared_steps())
            .unwrap_or_default();
        let started = self.checks.start_session(&prepared);
        match self.status.report(started) {
            Some((session, recipe_path)) => {
                Ok(ReviewScreen::new(session, self.checks, recipe_path))
            }
            None => Err(self),
        }
    }

    /// Shows the file, as part of a folder when one is given.
    pub fn show(&mut self, ui: &mut Ui, folder: Option<&CsvFolder>) -> Option<Transition> {
        let in_folder = folder.is_some();
        if self.checks.receive_checks() || self.checks.opened.new_characters.is_looking() {
            ui.ctx().request_repaint_after(Self::READING_REPAINT);
        }
        let mut transition = Panel::top("file_header")
            .show(ui, |ui| self.header(ui, folder))
            .inner;
        let mut action = self.step_bar(in_folder).show(ui);
        if let Some(Layer::File) = self.layer_rail().show(ui) {
            transition = transition.or(Some(Transition::RevisitReading));
        }
        action = action.or(Panel::left("columns")
            .resizable(true)
            .default_size(Self::LIST_WIDTH)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .show(ui, |ui| self.column_list(ui))
                    .inner
            })
            .inner);
        action = action.or(match &mut self.output {
            Some(output) => CentralPanel::default()
                .show(ui, |ui| output.show(ui, &self.checks.opened))
                .inner
                .then_some(Action::ShowColumns),
            None => self.column_area(ui),
        });
        action = action.or(self.shortcut(ui));
        let acted = action.and_then(|action| self.act(action, in_folder));
        transition.or(acted)
    }

    fn layer_rail(&self) -> LayerRail {
        let says = &texts().column_check;
        let selected = self.checks.selected();
        let column = selected.map_or(says.choose_a_column.to_string(), |column| {
            column.name.clone()
        });
        let changes = selected
            .and_then(|column| column.inspection.as_ref())
            .map_or(0, |inspection| inspection.changes());
        let values = match changes {
            0 => says.nothing_to_change.to_string(),
            _ => says.changes_ready.of(changes),
        };
        LayerRail::at(Layer::Column)
            .detail(Layer::File, file_name(&self.checks.opened.path))
            .detail(Layer::Column, column)
            .detail(Layer::Values, values)
    }

    /// Back to the folder or the start on the left; on the right the way on from where the
    /// file stands: keep or split the column, the next column, accept the file, the next file.
    fn step_bar(&self, in_folder: bool) -> StepBar<Action> {
        let says = &texts().column_check;
        let back = if in_folder {
            StepMove::new(texts().back_to_folder, Action::Back)
        } else {
            StepMove::new(texts().other_file_or_folder, Action::Back)
                .hint(texts().other_file_or_folder_hint)
        };
        let column = self.checks.selected().map(|column| column.name.clone());
        let bar = match self.checks.stage() {
            FileStage::Choosing => {
                let only_fine_left = !self.checks.has_columns_to_check();
                let note = if only_fine_left {
                    texts().keep_all_hint
                } else {
                    texts().choose_column_left
                };
                let bar = StepBar::new(note);
                if self.checks.columns_in(ColumnState::LooksFine).is_empty() {
                    bar
                } else {
                    bar.primary(
                        StepMove::new(texts().keep_all, Action::KeepAllFine)
                            .hint(texts().keep_all_hint)
                            .recommended(only_fine_left),
                    )
                }
            }
            FileStage::Reading => StepBar::new(says.reading_column)
                .primary(StepMove::new(says.go_to_values, Action::Split).enabled(false)),
            FileStage::Deciding { changes } => {
                let note = self
                    .checks
                    .selected()
                    .and_then(|column| column.inspection.as_ref())
                    .map(ColumnPage::decision_note)
                    .unwrap_or_default();
                let column = column.unwrap_or_default();
                let can_split = self.checks.can_split();
                let keep = Action::Keep(column);
                let bar = StepBar::new(note);
                if changes > 0 {
                    bar.secondary(
                        StepMove::new(says.leave, keep)
                            .hint(says.keep_and_next_hint)
                            .key(Self::KEEP_SHORTCUT),
                    )
                    .primary(
                        StepMove::new(says.go_to_values, Action::Split)
                            .hint(says.go_to_values_hint)
                            .recommended(true)
                            .enabled(can_split),
                    )
                } else {
                    bar.secondary(
                        StepMove::new(says.split_anyway, Action::Split)
                            .hint(texts().split_hint)
                            .enabled(can_split),
                    )
                    .primary(
                        StepMove::new(says.keep_and_next, keep)
                            .hint(says.keep_and_next_hint)
                            .recommended(true),
                    )
                }
            }
            FileStage::Settled => {
                let state = self.checks.selected().map(FileColumn::state);
                let note = format!(
                    "{}: {}",
                    column.unwrap_or_default(),
                    state.map(ColumnState::label).unwrap_or_default()
                );
                StepBar::new(note).primary(
                    StepMove::new(texts().next_column, Action::NextColumn)
                        .hint(texts().next_column_hint)
                        .recommended(true),
                )
            }
            FileStage::Finished => {
                let accept = if in_folder {
                    texts().accept_and_next
                } else {
                    texts().accept_file
                };
                StepBar::new(texts().all_columns_checked).primary(
                    StepMove::new(accept, Action::Accept)
                        .hint(texts().accept_file_hint)
                        .recommended(true),
                )
            }
            FileStage::Accepted => {
                let bar = StepBar::new(self.accepted_note());
                if in_folder {
                    bar.primary(
                        StepMove::new(texts().next_file, Action::NextFile).recommended(true),
                    )
                } else {
                    bar
                }
            }
        };
        bar.back(back).listening(self.output.is_none())
    }

    fn accepted_note(&self) -> String {
        let output = self
            .checks
            .accepted()
            .and_then(|accepted| accepted.output.as_ref());
        match output {
            Some(output) => {
                let written = self.checks.opened.workspace.resolve_project_path(output);
                format!("{} {}", texts().file_accepted_written, file_name(&written))
            }
            None => texts().file_accepted_nothing_written.to_string(),
        }
    }

    fn act(&mut self, action: Action, in_folder: bool) -> Option<Transition> {
        self.output = None;
        let outcome = match action {
            Action::Back => return Some(Transition::CloseFile),
            Action::Select(column) => {
                self.checks.choose(&column);
                Ok(())
            }
            Action::NextColumn => {
                self.checks.select_next();
                Ok(())
            }
            Action::Keep(column) => self.checks.keep(&column).map(|()| {
                self.status
                    .info(format!("'{column}' {}", texts().kept_as_it_is));
                self.checks.select_next();
            }),
            Action::KeepAllFine => self.checks.keep_all_fine().map(|kept| {
                self.status.info(texts().columns_kept_as_they_are.of(kept));
            }),
            Action::Reopen(column) => self.checks.reopen(&column),
            Action::Split => return Some(Transition::SplitColumn),
            Action::NextFile => return Some(Transition::NextFile),
            Action::Accept => {
                let accepted = self.checks.accept();
                return match self.status.report(accepted)? {
                    _ if in_folder => Some(Transition::NextFile),
                    Some(output) => {
                        let written = output.display();
                        self.status
                            .info(format!("{} {written}", texts().file_accepted_written));
                        None
                    }
                    None => {
                        self.status.info(texts().file_accepted_nothing_written);
                        None
                    }
                };
            }
            Action::WriteOutput => FileOutputPage::of(&self.checks).map(|page| {
                self.output = Some(page);
            }),
            Action::ShowColumns => Ok(()),
            Action::Prepare(rules) => {
                let decided = self.decided_columns();
                self.checks.prepare_further(&rules).map(|change| {
                    let mut said = Self::rules_added(&rules);
                    let undone: Vec<String> = change.among(&decided).touched().cloned().collect();
                    if !undone.is_empty() {
                        let columns = undone.join(VALUE_SEPARATOR);
                        let again = texts().columns_to_check_again.fill(&[&columns]);
                        said = format!("{said}{VALUE_SEPARATOR}{again}");
                    }
                    self.status.info(said);
                })
            }
        };
        self.status.report(outcome);
        None
    }

    /// What a status line says about rules added from a later step.
    pub fn rules_added(rules: &[PreparationRule]) -> String {
        let says = texts();
        let ops: Vec<NormalizeOp> = rules.iter().map(|rule| rule.op.clone()).collect();
        let scope = rules
            .first()
            .map(|rule| says.reading.scope(&rule.scope))
            .unwrap_or_default();
        says.reading
            .rule_added
            .fill(&[&scope, &says.rules_listed(&ops)])
    }

    fn header(&mut self, ui: &mut Ui, folder: Option<&CsvFolder>) -> Option<Transition> {
        let mut transition = None;
        let mut created = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(folder) = folder {
                let crumb = format!(
                    "{} ({}/{})",
                    folder.name(),
                    folder.accepted(),
                    texts().counted_files.of(folder.files.len())
                );
                ui.weak(crumb);
                ui.weak(Self::BREADCRUMB_SEPARATOR);
            }
            created = self.identity(ui);
            if self.new_characters_note(ui) {
                transition = Some(Transition::RevisitReading);
            }
        });
        if let Some(created) = created
            && self.status.report(created).is_some()
        {
            let reloaded = self.checks.reload();
            self.status.report(reloaded);
        }
        let chosen = self.status.show_offering(ui, &Self::OPENING_OFFERS);
        if let Some(Remedy::Act(fix)) = chosen {
            let reopened = Self::reopen(&self.checks.opened.path, fix);
            transition = reopened
                .and_then(|reopened| self.status.report(reopened))
                .map(|screen| Transition::OpenFile(Box::new(screen)));
        }
        transition
    }

    /// The characters the folder's accepted files did not have, with a way to the reading;
    /// returns whether that way was taken.
    fn new_characters_note(&mut self, ui: &mut Ui) -> bool {
        let found = self.checks.opened.new_characters.found();
        if found.is_empty() {
            return false;
        }
        let says = &texts().reading;
        let listed: Vec<String> = found
            .iter()
            .map(|&character| visible(&character.to_string()))
            .collect();
        ui.separator();
        ui.colored_label(
            ui.visuals().warn_fg_color,
            says.new_characters.of(found.len()),
        )
        .on_hover_text(format!(
            "{}: {}",
            says.new_characters_hint,
            listed.join(" ")
        ));
        ui.link(says.look_at_reading).clicked()
    }

    /// The file's name, how it was read and its project; returns a project created here.
    fn identity(&mut self, ui: &mut Ui) -> Option<anyhow::Result<()>> {
        let opened = &mut self.checks.opened;
        ui.heading(file_name(&opened.path))
            .on_hover_text(opened.path.display().to_string());
        ui.weak(opened.describe());
        Self::ragged_rows(ui, &self.checks.ragged);
        ui.separator();
        match opened.workspace.project() {
            Some(project) => {
                ui.label(format!("{} {}", texts().project, project.config().name))
                    .on_hover_text(project.root().display().to_string());
                None
            }
            None => {
                ui.weak(texts().checks_not_saved)
                    .on_hover_text(texts().no_project_hint);
                let folder = FileChoice::Folder
                    .button(texts().create_project)
                    .hint(texts().create_project_hint)
                    .show(ui, &opened.directory());
                folder
                    .and_then(|folder| self.status.report(folder))
                    .map(|folder| opened.create_project(&folder))
            }
        }
    }

    fn ragged_rows(ui: &mut Ui, ragged: &RaggedRows) {
        let kinds = [
            (
                &ragged.extra_fields,
                &texts().rows_with_extra_fields,
                texts().extra_fields_hint,
                ui.visuals().warn_fg_color,
            ),
            (
                &ragged.missing_fields,
                &texts().rows_with_missing_fields,
                texts().missing_fields_hint,
                ui.visuals().weak_text_color(),
            ),
        ];
        for (rows, counted, hint, colour) in kinds.into_iter().filter(|(rows, ..)| rows.rows > 0) {
            ui.colored_label(colour, counted.of(rows.rows))
                .on_hover_text(format!("{hint} {}", rows.examples.join(", ")));
        }
    }

    fn column_list(&self, ui: &mut Ui) -> Option<Action> {
        let total = self.checks.columns().len();
        let settled = self.checks.settled();
        ui.heading(texts().progress);
        ui.add(ShareBar::new(self.checks.settled_share()));
        ui.label(format!(
            "{settled} {} {total} {}",
            texts().of,
            texts().columns_checked
        ));
        ui.add_space(Self::SECTION_SPACING);

        let mut to_check = self.checks.columns_in(ColumnState::ToCheck);
        to_check.extend(self.checks.columns_in(ColumnState::InProgress));
        ui.heading(format!("{} ({})", texts().to_check, to_check.len()));
        let mut action = to_check
            .iter()
            .filter_map(|column| self.column_item(ui, column))
            .last();
        if to_check.is_empty() {
            ui.weak(texts().nothing_to_check);
        }

        let fine = self.checks.columns_in(ColumnState::LooksFine);
        if !fine.is_empty() {
            let header = format!("{} ({})", texts().look_fine, fine.len());
            let chosen = CollapsingHeader::new(header)
                .id_salt("looking_fine")
                .default_open(false)
                .show(ui, |ui| {
                    fine.iter()
                        .filter_map(|column| self.column_item(ui, column))
                        .last()
                })
                .body_returned
                .flatten();
            let keep_all = ui
                .button(texts().keep_all)
                .on_hover_text(texts().keep_all_hint)
                .clicked();
            action = action
                .or(chosen)
                .or(keep_all.then_some(Action::KeepAllFine));
        }
        ui.add_space(Self::SECTION_SPACING);

        let mut done = self.checks.columns_in(ColumnState::Split);
        done.extend(self.checks.columns_in(ColumnState::Kept));
        ui.heading(format!("{} ({})", texts().done, done.len()));
        let chosen = done
            .iter()
            .filter_map(|column| self.column_item(ui, column))
            .last();
        ui.add_space(Self::SECTION_SPACING);
        let write = self.write_output_button(ui, Button::new(texts().write_output));
        action.or(chosen).or(write)
    }

    fn write_output_button(&self, ui: &mut Ui, button: Button) -> Option<Action> {
        ui.add_enabled(self.checks.has_finished_split(), button)
            .on_hover_text(texts().write_output_hint)
            .on_disabled_hover_text(texts().nothing_split_yet)
            .clicked()
            .then_some(Action::WriteOutput)
    }

    fn column_item(&self, ui: &mut Ui, column: &FileColumn) -> Option<Action> {
        let selected = self.checks.selected().map(|chosen| chosen.name.as_str());
        let is_selected = selected == Some(column.name.as_str());
        let state = column.state();
        ui.horizontal(|ui| {
            ui.add(match state {
                _ if state.is_settled() => Mark::Done,
                _ if is_selected => Mark::Current,
                _ => Mark::Open,
            });
            let clicked = ui
                .selectable_label(is_selected, RichText::new(&column.name).strong())
                .clicked();
            Self::column_note(ui, column, state);
            (clicked && !is_selected).then(|| Action::Select(column.name.clone()))
        })
        .inner
    }

    fn column_note(ui: &mut Ui, column: &FileColumn, state: ColumnState) {
        let says = &texts().column_check;
        let suggestions = column
            .inspection
            .as_ref()
            .map_or(0, |inspection| inspection.suggestions().all().len());
        match column.recipe_name() {
            Some(recipe) if state == ColumnState::Split => {
                ui.weak(format!("{} {}", texts().split_with, file_stem(recipe)));
            }
            _ if state == ColumnState::ToCheck && column.is_being_read() => {
                ui.weak(says.reading).on_hover_text(says.reading_hint);
            }
            _ if state == ColumnState::ToCheck && column.is_sent_back() && suggestions == 0 => {
                ui.label(RichText::new(says.look_again).color(ui.visuals().warn_fg_color))
                    .on_hover_text(says.look_again_hint);
            }
            _ if state == ColumnState::ToCheck => {
                let note = says.suggestions.of(suggestions);
                ui.label(RichText::new(note).color(ui.visuals().warn_fg_color));
            }
            _ => {
                ui.weak(state.label());
            }
        }
    }

    /// The selected column: its values and profile views, the suggestions and what follows
    /// from them; or, with every column done, the acceptance of the file.
    fn column_area(&mut self, ui: &mut Ui) -> Option<Action> {
        let Some(column) = self.checks.selected() else {
            CentralPanel::default().show(ui, |ui| {
                ui.add_space(Self::SECTION_SPACING);
                if self.checks.is_finished() {
                    self.acceptance(ui);
                } else {
                    ui.weak(texts().choose_column_left);
                }
            });
            return None;
        };
        let name = column.name.clone();
        let state = column.state();
        let action = Panel::bottom("column_decision")
            .show(ui, |ui| self.decision_area(ui, &name, state))
            .inner;
        Panel::top("column_header").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(RichText::new(&name).strong());
                ui.weak(state.label());
                if let Some(inspection) = self
                    .checks
                    .selected()
                    .and_then(|column| column.inspection.as_ref())
                {
                    ui.separator();
                    ColumnPage::summary(ui, inspection);
                }
            });
        });
        match self.checks.selected_inspection_mut() {
            Some(inspection) => {
                Panel::left("column_values")
                    .resizable(true)
                    .default_size(Self::VALUES_WIDTH)
                    .show(ui, |ui| ColumnPage { inspection }.values(ui));
                let inspection = self.checks.selected_inspection_mut()?;
                CentralPanel::default().show(ui, |ui| ColumnPage { inspection }.views(ui));
            }
            None => {
                CentralPanel::default().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak(texts().column_check.reading_column);
                    });
                });
            }
        }
        action
    }

    fn decision_area(&mut self, ui: &mut Ui, name: &str, state: ColumnState) -> Option<Action> {
        ui.add_space(Self::SECTION_SPACING / 2.0);
        let action = match state {
            ColumnState::Kept => Self::settled_actions(ui, name, texts().kept_as_it_is, false),
            ColumnState::Split => {
                let recipe = self
                    .checks
                    .selected()
                    .and_then(FileColumn::recipe_name)
                    .map(file_stem)
                    .unwrap_or_default();
                let text = format!("{} {recipe}.", texts().split_with);
                Self::settled_actions(ui, name, &text, true)
            }
            _ => {
                let most = ui.ctx().content_rect().height() * Self::SUGGESTIONS_SHARE_OF_HEIGHT;
                let with_suggestions = self
                    .checks
                    .selected_inspection_mut()
                    .filter(|inspection| !inspection.suggestions().is_empty());
                let mut prepared = None;
                if let Some(inspection) = with_suggestions {
                    prepared = ScrollArea::vertical()
                        .id_salt("suggestions")
                        .max_height(most)
                        .show(ui, |ui| ColumnPage { inspection }.suggestions(ui))
                        .inner;
                    ui.separator();
                }
                let missing = self.missing_rules_offer(ui, name);
                match self.checks.selected_inspection_mut() {
                    Some(inspection) => ColumnPage::follow_up(ui, inspection),
                    None => {
                        ui.weak(texts().column_check.reading_column);
                    }
                }
                CollapsingHeader::new(texts().column_check.recipe_settings)
                    .id_salt("recipe_settings")
                    .default_open(false)
                    .show(ui, |ui| self.recipe_rows(ui));
                prepared
                    .map(|rule| vec![rule])
                    .or(missing)
                    .map(Action::Prepare)
            }
        };
        ui.add_space(Self::SECTION_SPACING / 2.0);
        action
    }

    /// The rules the chosen recipe was made with that the reading leaves out for the column,
    /// with the offer to add them; returns them when the offer is taken.
    fn missing_rules_offer(&self, ui: &mut Ui, column: &str) -> Option<Vec<PreparationRule>> {
        let missing = self.checks.missing_preparation();
        if missing.is_empty() {
            return None;
        }
        let says = &texts().reading;
        let added = ui
            .horizontal_wrapped(|ui| {
                let listed = texts().rules_listed(&missing);
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    says.missing_rules.fill(&[&listed]),
                );
                ui.button(says.add_missing_rules)
                    .on_hover_text(says.add_missing_rules_hint)
                    .clicked()
            })
            .inner;
        ui.separator();
        added.then(|| {
            missing
                .into_iter()
                .map(|op| PreparationRule::for_column(op, column))
                .collect()
        })
    }

    /// Every column is settled: what accepting does, or where the accepted file's output went.
    fn acceptance(&self, ui: &mut Ui) {
        ui.heading(texts().all_columns_checked);
        let Some(accepted) = self.checks.accepted() else {
            ui.label(texts().all_columns_checked_hint);
            return;
        };
        match &accepted.output {
            Some(output) => {
                let output = self.checks.opened.workspace.resolve_project_path(output);
                ui.horizontal(|ui| {
                    ui.label(texts().file_accepted_written);
                    path_label(ui, &output);
                });
            }
            None => {
                ui.label(texts().file_accepted_nothing_written);
            }
        }
    }

    fn settled_actions(ui: &mut Ui, column: &str, text: &str, can_review: bool) -> Option<Action> {
        ui.label(text);
        ui.horizontal(|ui| {
            let review = can_review
                && ui
                    .button(texts().review_again)
                    .on_hover_text(texts().review_again_hint)
                    .clicked();
            let reopen = ui
                .button(texts().reopen)
                .on_hover_text(texts().reopen_hint)
                .clicked();
            if review {
                Some(Action::Split)
            } else {
                reopen.then(|| Action::Reopen(column.to_string()))
            }
        })
        .inner
    }

    fn recipe_rows(&mut self, ui: &mut Ui) {
        let checks = &mut self.checks;
        let mut index = checks.recipe_index();
        let mut picked = None;
        Grid::new("recipe_choice")
            .num_columns(2)
            .spacing(Self::FORM_SPACING)
            .show(ui, |ui| {
                ui.label(texts().recipe);
                ui.horizontal(|ui| {
                    let selected = checks
                        .recipe()
                        .map(|check| check.label())
                        .unwrap_or_default();
                    ComboBox::from_id_salt("recipe")
                        .selected_text(selected)
                        .width(Self::RECIPE_LIST_WIDTH)
                        .show_ui(ui, |ui| {
                            for (option, check) in checks.recipes().iter().enumerate() {
                                ui.selectable_value(&mut index, option, check.label())
                                    .on_hover_text(check.path.display().to_string());
                            }
                        });
                    let directory = checks.opened.workspace.recipes_dir();
                    let opened = FileChoice::OpenRecipe
                        .button(texts().open_recipe)
                        .hint(texts().open_recipe_hint)
                        .show(ui, &directory);
                    let created = FileChoice::SaveRecipe
                        .button(texts().new_recipe_as)
                        .hint(texts().new_recipe_as_hint)
                        .show(ui, &directory);
                    picked = opened.or(created);
                });
                ui.end_row();
                if let Some(check) = checks.recipe() {
                    ui.label("");
                    ui.horizontal(|ui| {
                        match &check.status {
                            RecipeStatus::New => ui.label(texts().new_recipe),
                            RecipeStatus::Existing(recipe) => ui.label(format!(
                                "{} {}",
                                texts().resumes_recipe,
                                texts().steps.of(recipe.steps.len())
                            )),
                            RecipeStatus::Unreadable(problem) => ui.colored_label(
                                ui.visuals().error_fg_color,
                                texts().problems.describe(problem),
                            ),
                        };
                        path_label(ui, &check.path);
                    });
                    ui.end_row();
                    if matches!(check.status, RecipeStatus::New) {
                        Self::key_column_row(ui, checks);
                    }
                }
            });
        checks.choose_recipe_option(index);
        if let Some(path) = picked.and_then(|picked| self.status.report(picked)) {
            checks.choose_recipe(path);
        }
    }

    fn key_column_row(ui: &mut Ui, checks: &mut FileChecks) {
        ui.label(texts().key_column)
            .on_hover_text(texts().key_column_hint);
        let selected = checks
            .key_column
            .clone()
            .unwrap_or(texts().no_key_column.to_string());
        let headers = checks.opened.source.headers().to_vec();
        ComboBox::from_id_salt("key_column")
            .selected_text(selected)
            .width(Self::RECIPE_LIST_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut checks.key_column, None, texts().no_key_column);
                for header in headers {
                    ui.selectable_value(&mut checks.key_column, Some(header.clone()), header);
                }
            });
        ui.end_row();
    }

    fn shortcut(&mut self, ui: &mut Ui) -> Option<Action> {
        if self.output.is_some() || ui.ctx().egui_wants_keyboard_input() {
            return None;
        }
        let column = self.checks.selected()?;
        if column.state().is_settled() {
            return None;
        }
        let name = column.name.clone();
        if let Some(inspection) = self.checks.selected_inspection_mut() {
            ColumnPage::navigate(ui, inspection);
        }
        ui.input_mut(|input| input.consume_shortcut(&Self::KEEP_SHORTCUT))
            .then_some(Action::Keep(name))
    }
}

fn file_stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}
