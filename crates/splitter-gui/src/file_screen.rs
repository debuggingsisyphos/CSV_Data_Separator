use crate::app::Transition;
use crate::file_checks::{ColumnState, FileChecks, FileColumn};
use crate::graphics::{Mark, ShareBar, ShareRing};
use crate::messages;
use crate::opened_csv::{OpenedCsv, RecipeStatus};
use crate::pages::FileOutputPage;
use crate::review::{FinishedReview, Leave, ReviewScreen};
use crate::widgets::{FileChoice, StatusLine, file_name, path_label, primary_button};
use eframe::egui::{
    Align, Button, CentralPanel, CollapsingHeader, ComboBox, Grid, Key, Layout, Modifiers, Panel,
    RichText, ScrollArea, Ui,
};
use splitter_core::CsvFolder;
use std::path::Path;

struct ColumnSamples {
    column: String,
    values: Vec<String>,
}

enum Action {
    Select(String),
    Keep(String),
    KeepAllFine,
    Reopen(String),
    Split,
    WriteOutput,
    ShowColumns,
    Accept,
    NextFile,
}

/// One file's columns as a to-do list: keep the ones that are fine, split the ones that are not.
pub struct FileScreen {
    checks: FileChecks,
    samples: Option<ColumnSamples>,
    output: Option<FileOutputPage>,
    status: StatusLine,
}

impl FileScreen {
    const LIST_WIDTH: f32 = 340.0;
    const SECTION_SPACING: f32 = 12.0;
    const SAMPLE_VALUES_SHOWN: usize = 12;
    const RECIPE_LIST_WIDTH: f32 = 360.0;
    const FORM_SPACING: [f32; 2] = [16.0, 10.0];
    const KEEP_KEY: Key = Key::K;
    const SPLIT_KEY: Key = Key::Enter;
    const ACCEPT_KEY: Key = Key::Enter;
    const BREADCRUMB_SEPARATOR: &'static str = "›";

    pub fn new(mut checks: FileChecks) -> Self {
        checks.select_next();
        Self {
            checks,
            samples: None,
            output: None,
            status: StatusLine::default(),
        }
    }

    /// Opens a file; one with the same columns as an accepted file takes over its checks.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let mut checks = FileChecks::new(OpenedCsv::open(path)?)?;
        let taken_over = checks.take_over_known();
        let mut screen = Self::new(checks);
        if let Some(Some(taken_over)) = screen.status.report(taken_over) {
            screen.status.info(taken_over.describe());
        }
        Ok(screen)
    }

    pub fn path(&self) -> &Path {
        &self.checks.opened.path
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
            screen.checks.select(&finished.column);
        }
        if let Some(summary) = screen.status.report(finished.summary) {
            screen.status.info(summary);
        }
        screen.status.report(recorded);
        screen
    }

    /// Starts the review of the selected column.
    pub fn split(mut self: Box<Self>) -> Result<ReviewScreen, Box<Self>> {
        let started = self.checks.start_session();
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
        let transition = Panel::top("file_header")
            .show(ui, |ui| self.header(ui, folder))
            .inner;
        let mut action = Panel::left("columns")
            .resizable(true)
            .default_size(Self::LIST_WIDTH)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .show(ui, |ui| self.column_list(ui))
                    .inner
            })
            .inner;
        self.refresh_samples();
        action = action.or(CentralPanel::default()
            .show(ui, |ui| match &mut self.output {
                Some(output) => output
                    .show(ui, &self.checks.opened)
                    .then_some(Action::ShowColumns),
                None => self.column_details(ui, in_folder),
            })
            .inner);
        action = action.or(self.shortcut(ui));
        let acted = action.and_then(|action| self.act(action, in_folder));
        transition.or(acted)
    }

    fn act(&mut self, action: Action, in_folder: bool) -> Option<Transition> {
        self.output = None;
        let outcome = match action {
            Action::Select(column) => {
                self.checks.select(&column);
                Ok(())
            }
            Action::Keep(column) => self.checks.keep(&column).map(|()| {
                self.status
                    .info(format!("'{column}' {}", messages::KEPT_AS_IT_IS));
                self.checks.select_next();
            }),
            Action::KeepAllFine => self.checks.keep_all_fine().map(|kept| {
                self.status
                    .info(format!("{kept} {}", messages::COLUMNS_KEPT_AS_THEY_ARE));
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
                            .info(format!("{} {written}", messages::FILE_ACCEPTED_WRITTEN));
                        None
                    }
                    None => {
                        self.status.info(messages::FILE_ACCEPTED_NOTHING_WRITTEN);
                        None
                    }
                };
            }
            Action::WriteOutput => FileOutputPage::of(&self.checks).map(|page| {
                self.output = Some(page);
            }),
            Action::ShowColumns => Ok(()),
        };
        self.status.report(outcome);
        None
    }

    fn header(&mut self, ui: &mut Ui, folder: Option<&CsvFolder>) -> Option<Transition> {
        let mut transition = None;
        let mut created = None;
        ui.horizontal(|ui| {
            if let Some(folder) = folder {
                let crumb = format!(
                    "{} ({}/{} {})",
                    folder.name(),
                    folder.accepted(),
                    folder.files.len(),
                    messages::FILES_ACCEPTED_SHORT
                );
                if ui.link(crumb).clicked() {
                    transition = Some(Transition::CloseFile);
                }
                ui.weak(Self::BREADCRUMB_SEPARATOR);
            }
            let opened = &mut self.checks.opened;
            ui.heading(file_name(&opened.path))
                .on_hover_text(opened.path.display().to_string());
            ui.weak(opened.describe());
            ui.separator();
            match opened.workspace.project() {
                Some(project) => {
                    ui.label(format!("{} {}", messages::PROJECT, project.config().name))
                        .on_hover_text(project.root().display().to_string());
                }
                None => {
                    ui.weak(messages::CHECKS_NOT_SAVED)
                        .on_hover_text(messages::NO_PROJECT_HINT);
                    if ui
                        .button(messages::CREATE_PROJECT)
                        .on_hover_text(messages::CREATE_PROJECT_HINT)
                        .clicked()
                    {
                        created = FileChoice::pick_folder(&opened.directory())
                            .map(|folder| opened.create_project(&folder));
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close = if folder.is_some() {
                    messages::BACK_TO_FOLDER
                } else {
                    messages::CLOSE_FILE
                };
                if ui.button(close).clicked() {
                    transition = Some(Transition::CloseFile);
                }
                if ui
                    .button(messages::OTHER_FILE)
                    .on_hover_text(messages::OTHER_FILE_HINT)
                    .clicked()
                {
                    transition = FileChoice::OpenCsv
                        .pick(&self.checks.opened.path)
                        .and_then(|path| self.status.report(Self::open(&path)))
                        .map(|screen| Transition::OpenFile(Box::new(screen)));
                }
            });
        });
        if let Some(created) = created
            && self.status.report(created).is_some()
        {
            let reloaded = self.checks.reload();
            self.status.report(reloaded);
        }
        self.status.show(ui);
        transition
    }

    fn column_list(&self, ui: &mut Ui) -> Option<Action> {
        let total = self.checks.columns().len();
        let settled = self.checks.settled();
        ui.heading(messages::PROGRESS);
        ui.add(ShareBar::new(self.checks.settled_share()));
        ui.label(format!(
            "{settled} {} {total} {}",
            messages::OF,
            messages::COLUMNS_CHECKED
        ));
        ui.add_space(Self::SECTION_SPACING);

        let mut to_check = self.checks.columns_in(ColumnState::ToCheck);
        to_check.extend(self.checks.columns_in(ColumnState::InProgress));
        ui.heading(format!("{} ({})", messages::TO_CHECK, to_check.len()));
        let mut action = to_check
            .iter()
            .filter_map(|column| self.column_item(ui, column))
            .last();
        if to_check.is_empty() {
            ui.weak(messages::NOTHING_TO_CHECK);
        }

        let fine = self.checks.columns_in(ColumnState::LooksFine);
        if !fine.is_empty() {
            let header = format!("{} ({})", messages::LOOK_FINE, fine.len());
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
                .button(messages::KEEP_ALL)
                .on_hover_text(messages::KEEP_ALL_HINT)
                .clicked();
            action = action
                .or(chosen)
                .or(keep_all.then_some(Action::KeepAllFine));
        }
        ui.add_space(Self::SECTION_SPACING);

        let mut done = self.checks.columns_in(ColumnState::Split);
        done.extend(self.checks.columns_in(ColumnState::Kept));
        ui.heading(format!("{} ({})", messages::DONE, done.len()));
        let chosen = done
            .iter()
            .filter_map(|column| self.column_item(ui, column))
            .last();
        ui.add_space(Self::SECTION_SPACING);
        let write = self.write_output_button(ui, Button::new(messages::WRITE_OUTPUT));
        action.or(chosen).or(write)
    }

    fn write_output_button(&self, ui: &mut Ui, button: Button) -> Option<Action> {
        ui.add_enabled(self.checks.has_finished_split(), button)
            .on_hover_text(messages::WRITE_OUTPUT_HINT)
            .on_disabled_hover_text(messages::NOTHING_SPLIT_YET)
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
            let note = match column.recipe_name() {
                Some(recipe) if state == ColumnState::Split => {
                    format!("{} {}", messages::SPLIT_WITH, file_stem(recipe))
                }
                _ => state.label().to_string(),
            };
            ui.weak(note);
            (clicked && !is_selected).then(|| Action::Select(column.name.clone()))
        })
        .inner
    }

    fn column_details(&mut self, ui: &mut Ui, in_folder: bool) -> Option<Action> {
        let Some(column) = self.checks.selected() else {
            ui.add_space(Self::SECTION_SPACING);
            if !self.checks.is_finished() {
                ui.weak(messages::CHOOSE_COLUMN_LEFT);
                return None;
            }
            return self.acceptance(ui, in_folder);
        };
        let name = column.name.clone();
        let state = column.state();
        ui.add_space(Self::SECTION_SPACING);
        ui.horizontal(|ui| {
            ui.heading(RichText::new(&name).strong());
            ui.weak(state.label());
        });
        ui.horizontal(|ui| {
            ShareRing::labelled(ui, column.filled, messages::FILLED);
            ui.separator();
            ui.label(format!(
                "{:.1} {}",
                column.parts_per_value,
                messages::PARTS_PER_VALUE
            ))
            .on_hover_text(messages::PARTS_PER_VALUE_HINT);
        });
        ui.add_space(Self::SECTION_SPACING);
        if let Some(samples) = &self.samples {
            for value in &samples.values {
                ui.monospace(value);
            }
        }
        ui.add_space(Self::SECTION_SPACING);
        match state {
            ColumnState::Kept => Self::settled_actions(ui, &name, messages::KEPT_AS_IT_IS, false),
            ColumnState::Split => {
                let recipe = column.recipe_name().map(file_stem).unwrap_or_default();
                let text = format!("{} {recipe}.", messages::SPLIT_WITH);
                Self::settled_actions(ui, &name, &text, true)
            }
            _ => {
                self.recipe_rows(ui);
                self.decision_buttons(ui, &name, state)
            }
        }
    }

    fn acceptance(&self, ui: &mut Ui, in_folder: bool) -> Option<Action> {
        ui.heading(messages::ALL_COLUMNS_CHECKED);
        if let Some(accepted) = self.checks.accepted() {
            match &accepted.output {
                Some(output) => {
                    let output = self.checks.opened.workspace.resolve_project_path(output);
                    ui.horizontal(|ui| {
                        ui.label(messages::FILE_ACCEPTED_WRITTEN);
                        path_label(ui, &output);
                    });
                }
                None => {
                    ui.label(messages::FILE_ACCEPTED_NOTHING_WRITTEN);
                }
            }
            ui.add_space(Self::SECTION_SPACING);
            let next = in_folder && ui.add(primary_button(ui, messages::NEXT_FILE)).clicked();
            return next.then_some(Action::NextFile);
        }
        ui.label(messages::ALL_COLUMNS_CHECKED_HINT);
        ui.add_space(Self::SECTION_SPACING);
        let label = if in_folder {
            messages::ACCEPT_AND_NEXT
        } else {
            messages::ACCEPT_FILE
        };
        ui.horizontal(|ui| {
            let accept = primary_button(ui, label).shortcut_text(Self::ACCEPT_KEY.name());
            let accept = ui
                .add(accept)
                .on_hover_text(messages::ACCEPT_FILE_HINT)
                .clicked();
            let write = self.write_output_button(ui, Button::new(messages::WRITE_OUTPUT));
            accept.then_some(Action::Accept).or(write)
        })
        .inner
    }

    fn settled_actions(ui: &mut Ui, column: &str, text: &str, can_review: bool) -> Option<Action> {
        ui.label(text);
        ui.horizontal(|ui| {
            let review = can_review
                && ui
                    .button(messages::REVIEW_AGAIN)
                    .on_hover_text(messages::REVIEW_AGAIN_HINT)
                    .clicked();
            let reopen = ui
                .button(messages::REOPEN)
                .on_hover_text(messages::REOPEN_HINT)
                .clicked();
            if review {
                Some(Action::Split)
            } else {
                reopen.then(|| Action::Reopen(column.to_string()))
            }
        })
        .inner
    }

    fn decision_buttons(&self, ui: &mut Ui, column: &str, state: ColumnState) -> Option<Action> {
        let split_label = if state == ColumnState::InProgress {
            messages::CONTINUE_SPLITTING
        } else {
            messages::SPLIT
        };
        let splitting_suggested = state != ColumnState::LooksFine;
        ui.add_space(Self::SECTION_SPACING);
        ui.horizontal(|ui| {
            let split = if splitting_suggested {
                primary_button(ui, split_label)
            } else {
                Button::new(split_label)
            };
            let keep = if splitting_suggested {
                Button::new(messages::KEEP_AS_IT_IS)
            } else {
                primary_button(ui, messages::KEEP_AS_IT_IS)
            };
            let split = ui
                .add_enabled(
                    self.checks.can_split(),
                    split.shortcut_text(Self::SPLIT_KEY.name()),
                )
                .on_hover_text(messages::SPLIT_HINT)
                .clicked();
            let keep = ui
                .add(keep.shortcut_text(Self::KEEP_KEY.name()))
                .on_hover_text(messages::KEEP_HINT)
                .clicked();
            if split {
                Some(Action::Split)
            } else {
                keep.then(|| Action::Keep(column.to_string()))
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
                ui.label(messages::RECIPE);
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
                    if ui
                        .button(messages::OPEN_RECIPE)
                        .on_hover_text(messages::OPEN_RECIPE_HINT)
                        .clicked()
                    {
                        picked = FileChoice::OpenRecipe.pick(&directory);
                    }
                    if ui
                        .button(messages::NEW_RECIPE_AS)
                        .on_hover_text(messages::NEW_RECIPE_AS_HINT)
                        .clicked()
                    {
                        picked = FileChoice::SaveRecipe.pick(&directory);
                    }
                });
                ui.end_row();
                if let Some(check) = checks.recipe() {
                    ui.label("");
                    ui.horizontal(|ui| {
                        match &check.status {
                            RecipeStatus::New => ui.label(messages::NEW_RECIPE),
                            RecipeStatus::Existing(recipe) => ui.label(format!(
                                "{} {} {}",
                                messages::RESUMES_RECIPE,
                                recipe.steps.len(),
                                messages::STEPS
                            )),
                            RecipeStatus::Unreadable(error) => {
                                ui.colored_label(ui.visuals().error_fg_color, error)
                            }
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
        if let Some(path) = picked {
            checks.choose_recipe(path);
        }
    }

    fn key_column_row(ui: &mut Ui, checks: &mut FileChecks) {
        ui.label(messages::KEY_COLUMN)
            .on_hover_text(messages::KEY_COLUMN_HINT);
        let selected = checks
            .key_column
            .clone()
            .unwrap_or(messages::NO_KEY_COLUMN.to_string());
        let headers = checks.opened.source.headers().to_vec();
        ComboBox::from_id_salt("key_column")
            .selected_text(selected)
            .width(Self::RECIPE_LIST_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut checks.key_column, None, messages::NO_KEY_COLUMN);
                for header in headers {
                    ui.selectable_value(&mut checks.key_column, Some(header.clone()), header);
                }
            });
        ui.end_row();
    }

    fn shortcut(&self, ui: &mut Ui) -> Option<Action> {
        if self.output.is_some() || ui.ctx().egui_wants_keyboard_input() {
            return None;
        }
        let Some(column) = self.checks.selected() else {
            let can_accept = self.checks.is_finished() && self.checks.accepted().is_none();
            let accept = can_accept
                && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Self::ACCEPT_KEY));
            return accept.then_some(Action::Accept);
        };
        if column.state().is_settled() {
            return None;
        }
        let (keep, split) = ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Self::KEEP_KEY),
                input.consume_key(Modifiers::NONE, Self::SPLIT_KEY),
            )
        });
        if keep {
            Some(Action::Keep(column.name.clone()))
        } else {
            (split && self.checks.can_split()).then_some(Action::Split)
        }
    }

    fn refresh_samples(&mut self) {
        let Some(column) = self.checks.selected().map(|column| column.name.clone()) else {
            self.samples = None;
            return;
        };
        if self
            .samples
            .as_ref()
            .is_some_and(|samples| samples.column == column)
        {
            return;
        }
        let values = self
            .checks
            .opened
            .sample_values(&column, Self::SAMPLE_VALUES_SHOWN);
        self.samples = self
            .status
            .report(values)
            .map(|values| ColumnSamples { column, values });
    }
}

fn file_stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}
