use crate::app::Transition;
use crate::file_screen::FileScreen;
use crate::graphics::{Mark, ShareBar};
use crate::language::{Layer, texts};
use crate::notices::{Remedy, StatusLine};
use crate::widgets::{LayerRail, StepBar, StepMove, file_name, path_label};
use eframe::egui::{CentralPanel, Grid, Panel, RichText, ScrollArea, Ui};
use splitter_core::project::Project;
use splitter_core::{CsvFolder, FileState, Fix, FolderFile, Workspace};
use std::path::{Path, PathBuf};

enum FolderAction {
    Select(PathBuf),
    Open(PathBuf),
    /// Opens the selected file read another way, as a fix on the problem's card says.
    Reopen(Fix),
    CreateProject,
    Back,
}

/// How far the folder is, and so what the step bar offers.
enum FolderStage<'a> {
    NeedsProject,
    Empty,
    Choosing,
    Selected(&'a FolderFile),
    AllAccepted,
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
    if state.is_open() {
        texts().go_to_columns
    } else {
        texts().look_again_file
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

    fn stage(&self) -> FolderStage<'_> {
        if self.workspace.project().is_none() {
            return FolderStage::NeedsProject;
        }
        if self.folder.files.is_empty() {
            return FolderStage::Empty;
        }
        match self.selected.as_deref().and_then(|path| self.file(path)) {
            Some(file) => FolderStage::Selected(file),
            None if self.folder.is_done() => FolderStage::AllAccepted,
            None => FolderStage::Choosing,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Transition> {
        let reopen = Panel::top("folder_header")
            .show(ui, |ui| self.header(ui))
            .inner;
        let mut action = self.step_bar().show(ui).or(reopen);
        let file = self
            .selected
            .as_deref()
            .map_or(texts().column_check.choose_a_file.to_string(), file_name);
        LayerRail::at(Layer::File)
            .detail(Layer::File, file)
            .show(ui);
        let chosen = Panel::left("folder_files")
            .resizable(true)
            .default_size(Self::LIST_WIDTH)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .show(ui, |ui| self.file_list(ui))
                    .inner
            })
            .inner;
        action = action.or(chosen);
        CentralPanel::default().show(ui, |ui| self.details(ui));
        action.and_then(|action| self.act(action))
    }

    /// Back to the start on the left; on the right the way on from where the folder stands:
    /// create its project, or open the selected file.
    fn step_bar(&self) -> StepBar<FolderAction> {
        let bar = match self.stage() {
            FolderStage::NeedsProject => StepBar::new(texts().folder_needs_project).primary(
                StepMove::new(texts().create_project_here, FolderAction::CreateProject)
                    .hint(texts().folder_needs_project_hint)
                    .recommended(true),
            ),
            FolderStage::Empty => StepBar::new(texts().no_csv_files),
            FolderStage::Choosing => StepBar::new(texts().choose_file_left),
            FolderStage::AllAccepted => StepBar::new(texts().all_files_accepted),
            FolderStage::Selected(file) => {
                let note = format!("{}: {}", file.name(), state_label(file.state));
                StepBar::new(note).primary(
                    StepMove::new(
                        open_label(file.state),
                        FolderAction::Open(file.path.clone()),
                    )
                    .recommended(file.state.is_open()),
                )
            }
        };
        bar.back(
            StepMove::new(texts().other_file_or_folder, FolderAction::Back)
                .hint(texts().other_file_or_folder_hint),
        )
    }

    fn act(&mut self, action: FolderAction) -> Option<Transition> {
        match action {
            FolderAction::Select(path) => {
                self.selected = Some(path);
                None
            }
            FolderAction::Open(path) => {
                self.selected = Some(path.clone());
                self.status
                    .report(FileScreen::open(&path))
                    .map(|screen| Transition::OpenFile(Box::new(screen)))
            }
            FolderAction::Reopen(fix) => {
                let reopened = FileScreen::reopen(self.selected.as_deref()?, fix)?;
                self.status
                    .report(reopened)
                    .map(|screen| Transition::OpenFile(Box::new(screen)))
            }
            FolderAction::CreateProject => {
                let created = Project::init(&self.folder.directory);
                if let Some(project) = self.status.report(created) {
                    self.workspace = Workspace::of_project(project);
                    self.refresh();
                }
                None
            }
            FolderAction::Back => Some(Transition::CloseFolder),
        }
    }

    fn header(&mut self, ui: &mut Ui) -> Option<FolderAction> {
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
        });
        match self.status.show_offering(ui, &FileScreen::OPENING_OFFERS)? {
            Remedy::Act(fix) => Some(FolderAction::Reopen(fix)),
            Remedy::FileChosen(_) => None,
        }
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

    fn details(&self, ui: &mut Ui) {
        ui.add_space(Self::SECTION_SPACING);
        let file = match self.stage() {
            FolderStage::NeedsProject => {
                ui.heading(texts().folder_needs_project);
                ui.label(texts().folder_needs_project_hint);
                return;
            }
            FolderStage::Empty => {
                ui.weak(texts().no_csv_files);
                return;
            }
            FolderStage::Choosing => return,
            FolderStage::AllAccepted => {
                self.summary(ui);
                return;
            }
            FolderStage::Selected(file) => file,
        };
        if self.folder.is_done() {
            self.summary(ui);
            ui.add_space(Self::SECTION_SPACING);
        }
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_checks::FileChecks;
    use crate::opened_csv::OpenedCsv;

    const DEMO: &[u8] = include_bytes!("../../../examples/demo/notebooks_de.csv");
    const FIRST_FILE: &str = "januar.csv";
    const SECOND_FILE: &str = "februar.csv";
    const DEMO_COLUMNS: [&str; 2] = ["Artikelnummer", "Bezeichnung"];

    fn accept_as_it_is(path: &Path) {
        let mut checks = FileChecks::new(OpenedCsv::open(path).unwrap()).unwrap();
        for column in DEMO_COLUMNS {
            checks.keep(column).unwrap();
        }
        checks.accept().unwrap();
    }

    fn stage_name(screen: &FolderScreen) -> String {
        match screen.stage() {
            FolderStage::NeedsProject => "needs project".into(),
            FolderStage::Empty => "empty".into(),
            FolderStage::Choosing => "choosing".into(),
            FolderStage::Selected(file) => format!("selected {}", file.name()),
            FolderStage::AllAccepted => "all accepted".into(),
        }
    }

    #[test]
    fn the_stage_follows_the_project_and_the_accepted_files() {
        let folder = tempfile::tempdir().unwrap();
        for name in [FIRST_FILE, SECOND_FILE] {
            std::fs::write(folder.path().join(name), DEMO).unwrap();
        }
        let mut screen = FolderScreen::open(folder.path()).unwrap();
        assert_eq!(stage_name(&screen), "needs project");
        screen.act(FolderAction::CreateProject);
        assert_eq!(stage_name(&screen), format!("selected {SECOND_FILE}"));
        let first = screen.folder.directory.join(FIRST_FILE);
        screen.act(FolderAction::Select(first));
        assert_eq!(stage_name(&screen), format!("selected {FIRST_FILE}"));
        for name in [FIRST_FILE, SECOND_FILE] {
            accept_as_it_is(&screen.folder.directory.join(name));
        }
        screen.refresh();
        assert_eq!(stage_name(&screen), "all accepted");
    }

    #[test]
    fn a_folder_without_csv_files_has_nothing_to_open() {
        let folder = tempfile::tempdir().unwrap();
        let mut screen = FolderScreen::open(folder.path()).unwrap();
        screen.act(FolderAction::CreateProject);
        assert_eq!(stage_name(&screen), "empty");
    }
}
