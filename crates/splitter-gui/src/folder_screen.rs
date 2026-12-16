use crate::app::Transition;
use crate::file_dialog::FileChoice;
use crate::file_screen::FileScreen;
use crate::graphics::{Mark, ShareBar};
use crate::language::{Layer, texts};
use crate::notices::StatusLine;
use crate::widgets::{LayerRail, file_name, path_label, primary_button};
use eframe::egui::{
    Align, Button, CentralPanel, Grid, Key, Layout, Modifiers, Panel, RichText, ScrollArea, Ui,
};
use splitter_core::project::Project;
use splitter_core::{CsvFolder, FileState, FolderFile, Workspace};
use std::path::{Path, PathBuf};

enum FolderAction {
    Select(PathBuf),
    Open(PathBuf),
    CreateProject,
}

fn state_label(state: FileState) -> &'static str {
    match state {
        FileState::New => texts().file_new,
        FileState::InProgress => texts().in_progress,
        FileState::Accepted => texts().file_accepted,
        FileState::Changed => texts().file_changed,
    }
}

fn open_label(state: FileState) -> &'static str {
    match state {
        FileState::New => texts().open_file,
        FileState::InProgress => texts().continue_file,
        FileState::Accepted | FileState::Changed => texts().check_file_again,
    }
}

/// The CSV files of a folder as a to-do list: each is opened, checked column by column and
/// accepted, then the next one comes up.
pub struct FolderScreen {
    workspace: Workspace,
    folder: CsvFolder,
    selected: Option<PathBuf>,
    status: StatusLine,
}

impl FolderScreen {
    const LIST_WIDTH: f32 = 340.0;
    const SECTION_SPACING: f32 = 12.0;
    const FORM_SPACING: [f32; 2] = [16.0, 6.0];
    const OPEN_KEY: Key = Key::Enter;

    pub fn open(directory: &Path) -> anyhow::Result<Self> {
        let directory = directory
            .canonicalize()
            .unwrap_or_else(|_| directory.to_path_buf());
        let workspace = Workspace::locate(&directory);
        let folder = CsvFolder::read(&workspace, &directory)?;
        let mut screen = Self {
            workspace,
            folder,
            selected: None,
            status: StatusLine::default(),
        };
        screen.select_next_open();
        Ok(screen)
    }

    pub fn folder(&self) -> &CsvFolder {
        &self.folder
    }

    /// The folder as the checklist has it now, e.g. after a file was checked.
    pub fn refresh(&mut self) {
        let reread = self.folder.reread(&self.workspace);
        if let Some(folder) = self.status.report(reread) {
            self.folder = folder;
        }
        self.select_next_open();
    }

    /// Opens the next file still to accept after the given one, if there is one.
    pub fn open_next(&mut self, after: &Path) -> Option<FileScreen> {
        self.refresh();
        let next = self.folder.next_open(after)?.path.clone();
        self.selected = Some(next.clone());
        self.status.report(FileScreen::open(&next))
    }

    fn select_next_open(&mut self) {
        let still_listed = self
            .selected
            .as_deref()
            .and_then(|selected| self.file(selected))
            .is_some_and(|file| file.state.is_open());
        if !still_listed {
            self.selected = self
                .folder
                .files
                .iter()
                .find(|file| file.state.is_open())
                .map(|file| file.path.clone());
        }
    }

    fn file(&self, path: &Path) -> Option<&FolderFile> {
        self.folder.files.iter().find(|file| file.path == path)
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Transition> {
        let mut transition = Panel::top("folder_header")
            .show(ui, |ui| self.header(ui))
            .inner;
        let file = self
            .selected
            .as_deref()
            .map_or(texts().column_check.choose_a_file.to_string(), file_name);
        LayerRail::at(Layer::File)
            .detail(Layer::File, file)
            .show(ui);
        let mut action = Panel::left("folder_files")
            .resizable(true)
            .default_size(Self::LIST_WIDTH)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .show(ui, |ui| self.file_list(ui))
                    .inner
            })
            .inner;
        action = action.or(CentralPanel::default()
            .show(ui, |ui| self.details(ui))
            .inner);
        action = action.or(self.shortcut(ui));
        if let Some(action) = action {
            transition = transition.or(self.act(action));
        }
        transition
    }

    fn act(&mut self, action: FolderAction) -> Option<Transition> {
        match action {
            FolderAction::Select(path) => {
                self.selected = Some(path);
                None
            }
            FolderAction::Open(path) => self
                .status
                .report(FileScreen::open(&path))
                .map(|screen| Transition::OpenFile(Box::new(screen))),
            FolderAction::CreateProject => {
                let created = Project::init(&self.folder.directory);
                if let Some(project) = self.status.report(created) {
                    self.workspace = Workspace::of_project(project);
                    self.refresh();
                }
                None
            }
        }
    }

    fn header(&mut self, ui: &mut Ui) -> Option<Transition> {
        let mut transition = None;
        ui.horizontal(|ui| {
            ui.heading(self.folder.name())
                .on_hover_text(self.folder.directory.display().to_string());
            ui.weak(texts().counted_csv_files.of(self.folder.files.len()));
            ui.separator();
            match self.workspace.project() {
                Some(project) => {
                    ui.label(format!("{} {}", texts().project, project.config().name))
                        .on_hover_text(project.root().display().to_string());
                }
                None => {
                    ui.weak(texts().checks_not_saved);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(texts().close_file).clicked() {
                    transition = Some(Transition::CloseFolder);
                }
                let picked = FileChoice::Folder
                    .button(texts().other_folder)
                    .show(ui, &self.folder.directory);
                let opened_other = picked
                    .and_then(|picked| self.status.report(picked))
                    .and_then(|path| self.status.report(Self::open(&path)))
                    .map(|screen| Transition::OpenFolder(Box::new(screen)));
                transition = transition.take().or(opened_other);
            });
        });
        self.status.show(ui);
        transition
    }

    fn file_list(&self, ui: &mut Ui) -> Option<FolderAction> {
        let total = self.folder.files.len();
        let accepted = self.folder.accepted();
        ui.heading(texts().progress);
        ui.add(ShareBar::new(self.folder.accepted_share()));
        ui.label(format!(
            "{accepted} {} {total} {}",
            texts().of,
            texts().files_accepted
        ));
        ui.add_space(Self::SECTION_SPACING);
        let (open, done): (Vec<&FolderFile>, Vec<&FolderFile>) = self
            .folder
            .files
            .iter()
            .partition(|file| file.state.is_open());
        ui.heading(format!("{} ({})", texts().to_check, open.len()));
        if open.is_empty() {
            ui.weak(texts().no_file_left);
        }
        let chosen = open
            .iter()
            .filter_map(|file| self.file_item(ui, file))
            .last();
        ui.add_space(Self::SECTION_SPACING);
        ui.heading(format!("{} ({})", texts().accepted_files, done.len()));
        let accepted_chosen = done
            .iter()
            .filter_map(|file| self.file_item(ui, file))
            .last();
        chosen.or(accepted_chosen)
    }

    fn file_item(&self, ui: &mut Ui, file: &FolderFile) -> Option<FolderAction> {
        let is_selected = self.selected.as_deref() == Some(file.path.as_path());
        ui.horizontal(|ui| {
            ui.add(match file.state {
                FileState::Accepted => Mark::Done,
                _ if is_selected => Mark::Current,
                _ => Mark::Open,
            });
            let clicked = ui
                .selectable_label(is_selected, RichText::new(file.name()).strong())
                .clicked();
            ui.weak(state_label(file.state));
            (clicked && !is_selected).then(|| FolderAction::Select(file.path.clone()))
        })
        .inner
    }

    fn details(&self, ui: &mut Ui) -> Option<FolderAction> {
        ui.add_space(Self::SECTION_SPACING);
        if self.workspace.project().is_none() {
            return Self::project_offer(ui);
        }
        if self.folder.files.is_empty() {
            ui.weak(texts().no_csv_files);
            return None;
        }
        if self.folder.is_done() {
            self.summary(ui);
        }
        let file = self.selected.as_deref().and_then(|path| self.file(path))?;
        ui.add_space(Self::SECTION_SPACING);
        ui.horizontal(|ui| {
            ui.heading(RichText::new(file.name()).strong());
            ui.weak(state_label(file.state));
        });
        if let Some(checked) = &file.checked {
            ui.label(format!(
                "{} {} {}, {} {}",
                texts().columns_prefix,
                checked.kept_columns(),
                texts().kept,
                checked.split_columns(),
                texts().split_state
            ));
            if let Some(output) = checked
                .accepted
                .as_ref()
                .and_then(|accepted| accepted.output.as_ref())
            {
                ui.horizontal(|ui| {
                    ui.weak(texts().output_file);
                    path_label(ui, &self.workspace.resolve_project_path(output));
                });
            }
        }
        if file.state == FileState::Changed {
            ui.colored_label(ui.visuals().warn_fg_color, texts().file_changed_hint);
        }
        ui.add_space(Self::SECTION_SPACING);
        let label = open_label(file.state);
        let button = if file.state.is_open() {
            primary_button(ui, label)
        } else {
            Button::new(label)
        };
        ui.add(button.shortcut_text(Self::OPEN_KEY.name()))
            .clicked()
            .then(|| FolderAction::Open(file.path.clone()))
    }

    fn project_offer(ui: &mut Ui) -> Option<FolderAction> {
        ui.heading(texts().folder_needs_project);
        ui.label(texts().folder_needs_project_hint);
        ui.add_space(Self::SECTION_SPACING);
        let create = primary_button(ui, texts().create_project_here);
        ui.add(create)
            .clicked()
            .then_some(FolderAction::CreateProject)
    }

    fn summary(&self, ui: &mut Ui) {
        let summary = self.folder.summary();
        ui.heading(texts().all_files_accepted);
        Grid::new("folder_summary")
            .num_columns(2)
            .spacing(Self::FORM_SPACING)
            .show(ui, |ui| {
                let figures = [
                    (texts().files, summary.files),
                    (texts().kept_columns, summary.columns_kept),
                    (texts().split_columns, summary.columns_split),
                    (texts().rows_written, summary.rows_written),
                ];
                for (label, figure) in figures {
                    ui.label(label);
                    ui.strong(figure.to_string());
                    ui.end_row();
                }
            });
    }

    fn shortcut(&self, ui: &mut Ui) -> Option<FolderAction> {
        if ui.ctx().egui_wants_keyboard_input() || self.workspace.project().is_none() {
            return None;
        }
        let selected = self.selected.clone()?;
        ui.input_mut(|input| input.consume_key(Modifiers::NONE, Self::OPEN_KEY))
            .then_some(FolderAction::Open(selected))
    }
}
