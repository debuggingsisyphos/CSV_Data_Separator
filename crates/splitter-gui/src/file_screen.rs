use crate::app::Transition;
use crate::file_checks::{ColumnState, FileChecks, FileColumn};
use crate::file_dialog::FileChoice;
use crate::graphics::{Mark, ShareBar, ShareRing};
use crate::language::{Texts, texts};
use crate::notices::{Offer, Remedy, StatusLine};
use crate::opened_csv::{OpenedCsv, RecipeStatus};
use crate::pages::FileOutputPage;
use crate::review::{FinishedReview, Leave, ReviewScreen};
use crate::widgets::{file_name, path_label, primary_button};
use eframe::egui::{
    Align, Button, CentralPanel, CollapsingHeader, ComboBox, Grid, Key, Layout, Modifiers, Panel,
    RichText, ScrollArea, Ui,
};
use splitter_core::{CsvFolder, DialectOverrides, Fix, TextEncoding};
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
        Self::open_as(path, DialectOverrides::default())
    }

    fn open_as(path: &Path, overrides: DialectOverrides) -> anyhow::Result<Self> {
        let mut checks = FileChecks::new(OpenedCsv::open_as(path, overrides)?)?;
        let taken_over = checks.take_over_known();
        let mut screen = Self::new(checks);
        if let Some(Some(taken_over)) = screen.status.report(taken_over) {
            screen.status.info(taken_over.describe());
        }
        if let Some(problem) = screen.checks.opened.source.encoding_problem() {
            screen.status.problem(problem);
        }
        Ok(screen)
    }

    fn open_repaired(path: &Path) -> anyhow::Result<Self> {
        let repaired = DialectOverrides {
            encoding: Some(TextEncoding::Utf8Twice),
            ..DialectOverrides::default()
        };
        Self::open_as(path, repaired)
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
                    "{} ({}/{})",
                    folder.name(),
                    folder.accepted(),
                    texts().counted_files.of(folder.files.len())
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
                    ui.label(format!("{} {}", texts().project, project.config().name))
                        .on_hover_text(project.root().display().to_string());
                }
                None => {
                    ui.weak(texts().checks_not_saved)
                        .on_hover_text(texts().no_project_hint);
                    let folder = FileChoice::Folder
                        .button(texts().create_project)
                        .hint(texts().create_project_hint)
                        .show(ui, &opened.directory());
                    created = folder
                        .and_then(|folder| self.status.report(folder))
                        .map(|folder| opened.create_project(&folder));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close = if folder.is_some() {
                    texts().back_to_folder
                } else {
                    texts().close_file
                };
                if ui.button(close).clicked() {
                    transition = Some(Transition::CloseFile);
                }
                let other = FileChoice::OpenCsv
                    .button(texts().other_file)
                    .hint(texts().other_file_hint)
                    .show(ui, &self.checks.opened.path);
                let opened_other = other
                    .and_then(|other| self.status.report(other))
                    .and_then(|path| self.status.report(Self::open(&path)))
                    .map(|screen| Transition::OpenFile(Box::new(screen)));
                transition = transition.take().or(opened_other);
            });
        });
        if let Some(created) = created
            && self.status.report(created).is_some()
        {
            let reloaded = self.checks.reload();
            self.status.report(reloaded);
        }
        let offers = [Offer::Act(Fix::ReadRepaired)];
        if let Some(Remedy::Act(Fix::ReadRepaired)) = self.status.show_offering(ui, &offers) {
            let repaired = Self::open_repaired(&self.checks.opened.path);
            transition = self
                .status
                .report(repaired)
                .map(|screen| Transition::OpenFile(Box::new(screen)));
        }
        transition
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
            let note = match column.recipe_name() {
                Some(recipe) if state == ColumnState::Split => {
                    format!("{} {}", texts().split_with, file_stem(recipe))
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
                ui.weak(texts().choose_column_left);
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
            ShareRing::labelled(ui, column.filled, texts().filled);
            ui.separator();
            ui.label(format!(
                "{} {}",
                texts().decimal(column.parts_per_value, Texts::ONE_PLACE),
                texts().parts_per_value
            ))
            .on_hover_text(texts().parts_per_value_hint);
        });
        ui.add_space(Self::SECTION_SPACING);
        if let Some(samples) = &self.samples {
            for value in &samples.values {
                ui.monospace(value);
            }
        }
        ui.add_space(Self::SECTION_SPACING);
        match state {
            ColumnState::Kept => Self::settled_actions(ui, &name, texts().kept_as_it_is, false),
            ColumnState::Split => {
                let recipe = column.recipe_name().map(file_stem).unwrap_or_default();
                let text = format!("{} {recipe}.", texts().split_with);
                Self::settled_actions(ui, &name, &text, true)
            }
            _ => {
                self.recipe_rows(ui);
                self.decision_buttons(ui, &name, state)
            }
        }
    }

    fn acceptance(&self, ui: &mut Ui, in_folder: bool) -> Option<Action> {
        ui.heading(texts().all_columns_checked);
        if let Some(accepted) = self.checks.accepted() {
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
            ui.add_space(Self::SECTION_SPACING);
            let next = in_folder && ui.add(primary_button(ui, texts().next_file)).clicked();
            return next.then_some(Action::NextFile);
        }
        ui.label(texts().all_columns_checked_hint);
        ui.add_space(Self::SECTION_SPACING);
        let label = if in_folder {
            texts().accept_and_next
        } else {
            texts().accept_file
        };
        ui.horizontal(|ui| {
            let accept = primary_button(ui, label).shortcut_text(Self::ACCEPT_KEY.name());
            let accept = ui
                .add(accept)
                .on_hover_text(texts().accept_file_hint)
                .clicked();
            let write = self.write_output_button(ui, Button::new(texts().write_output));
            accept.then_some(Action::Accept).or(write)
        })
        .inner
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

    fn decision_buttons(&self, ui: &mut Ui, column: &str, state: ColumnState) -> Option<Action> {
        let split_label = if state == ColumnState::InProgress {
            texts().continue_splitting
        } else {
            texts().split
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
                Button::new(texts().keep_as_it_is)
            } else {
                primary_button(ui, texts().keep_as_it_is)
            };
            let split = ui
                .add_enabled(
                    self.checks.can_split(),
                    split.shortcut_text(Self::SPLIT_KEY.name()),
                )
                .on_hover_text(texts().split_hint)
                .clicked();
            let keep = ui
                .add(keep.shortcut_text(Self::KEEP_KEY.name()))
                .on_hover_text(texts().keep_hint)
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
