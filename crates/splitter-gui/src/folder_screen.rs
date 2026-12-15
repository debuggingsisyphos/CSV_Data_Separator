use crate::app::Transition;
use crate::file_screen::FileScreen;
use crate::graphics::{Mark, ShareBar};
use crate::messages;
use crate::widgets::{FileChoice, StatusLine, path_label, primary_button};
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
        FileState::New => messages::FILE_NEW,
        FileState::InProgress => messages::IN_PROGRESS,
        FileState::Accepted => messages::FILE_ACCEPTED,
        FileState::Changed => messages::FILE_CHANGED,
    }
}

fn open_label(state: FileState) -> &'static str {
    match state {
        FileState::New => messages::OPEN_FILE,
        FileState::InProgress => messages::CONTINUE_FILE,
        FileState::Accepted | FileState::Changed => messages::CHECK_FILE_AGAIN,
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
            ui.weak(format!(
                "{} {}",
                self.folder.files.len(),
                messages::CSV_FILES_LOWER
            ));
            ui.separator();
            match self.workspace.project() {
                Some(project) => {
                    ui.label(format!("{} {}", messages::PROJECT, project.config().name))
                        .on_hover_text(project.root().display().to_string());
                }
                None => {
                    ui.weak(messages::CHECKS_NOT_SAVED);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(messages::CLOSE_FILE).clicked() {
                    transition = Some(Transition::CloseFolder);
                }
                if ui.button(messages::OTHER_FOLDER).clicked() {
                    transition = FileChoice::pick_folder(&self.folder.directory)
                        .and_then(|path| self.status.report(Self::open(&path)))
                        .map(|screen| Transition::OpenFolder(Box::new(screen)));
                }
            });
        });
        self.status.show(ui);
        transition
    }

    fn file_list(&self, ui: &mut Ui) -> Option<FolderAction> {
        let total = self.folder.files.len();
        let accepted = self.folder.accepted();
        ui.heading(messages::PROGRESS);
        ui.add(ShareBar::new(self.folder.accepted_share()));
        ui.label(format!(
            "{accepted} {} {total} {}",
            messages::OF,
            messages::FILES_ACCEPTED
        ));
        ui.add_space(Self::SECTION_SPACING);
        let (open, done): (Vec<&FolderFile>, Vec<&FolderFile>) = self
            .folder
            .files
            .iter()
            .partition(|file| file.state.is_open());
        ui.heading(format!("{} ({})", messages::TO_CHECK, open.len()));
        if open.is_empty() {
            ui.weak(messages::NO_FILE_LEFT);
        }
        let chosen = open
            .iter()
            .filter_map(|file| self.file_item(ui, file))
            .last();
        ui.add_space(Self::SECTION_SPACING);
        ui.heading(format!("{} ({})", messages::ACCEPTED_FILES, done.len()));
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
            ui.weak(messages::NO_CSV_FILES);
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
                messages::COLUMNS_PREFIX,
                checked.kept_columns(),
                messages::KEPT,
                checked.split_columns(),
                messages::SPLIT_STATE
            ));
            if let Some(output) = checked
                .accepted
                .as_ref()
                .and_then(|accepted| accepted.output.as_ref())
            {
                ui.horizontal(|ui| {
                    ui.weak(messages::OUTPUT_FILE);
                    path_label(ui, &self.workspace.resolve_project_path(output));
                });
            }
        }
        if file.state == FileState::Changed {
            ui.colored_label(ui.visuals().warn_fg_color, messages::FILE_CHANGED_HINT);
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
        ui.heading(messages::FOLDER_NEEDS_PROJECT);
        ui.label(messages::FOLDER_NEEDS_PROJECT_HINT);
        ui.add_space(Self::SECTION_SPACING);
        let create = primary_button(ui, messages::CREATE_PROJECT_HERE);
        ui.add(create)
            .clicked()
            .then_some(FolderAction::CreateProject)
    }

    fn summary(&self, ui: &mut Ui) {
        let summary = self.folder.summary();
        ui.heading(messages::ALL_FILES_ACCEPTED);
        Grid::new("folder_summary")
            .num_columns(2)
            .spacing(Self::FORM_SPACING)
            .show(ui, |ui| {
                let figures = [
                    (messages::FILES, summary.files),
                    (messages::KEPT_COLUMNS, summary.columns_kept),
                    (messages::SPLIT_COLUMNS, summary.columns_split),
                    (messages::ROWS_WRITTEN, summary.rows_written),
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
