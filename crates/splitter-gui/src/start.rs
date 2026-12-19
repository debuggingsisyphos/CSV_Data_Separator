use crate::app::{LaunchOptions, Transition};
use crate::appearance::Appearance;
use crate::file_dialog::FileChoice;
use crate::file_screen::FileScreen;
use crate::folder_screen::FolderScreen;
use crate::graphics::StepBadge;
use crate::language::{self, Language, texts};
use crate::notices::{InlineError, Remedy, StatusLine};
use crate::reading_screen::ReadingScreen;
use crate::settings::Settings;
use crate::tutorial::Practice;
use crate::widgets::{StepBar, StepMove, entered};
use eframe::egui::{
    Align, CentralPanel, ComboBox, Frame, Layout, RichText, ScrollArea, TextEdit, Ui,
};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct StartScreen {
    path: String,
    status: StatusLine,
}

/// What the start card's path names, and so what Open does.
enum StartTarget {
    Nothing,
    File(PathBuf),
    Folder(PathBuf),
    Missing,
}

impl StartTarget {
    fn of(typed: &str) -> Self {
        let typed = typed.trim();
        let path = PathBuf::from(typed);
        if typed.is_empty() {
            Self::Nothing
        } else if path.is_dir() {
            Self::Folder(path)
        } else if path.is_file() {
            Self::File(path)
        } else {
            Self::Missing
        }
    }

    fn can_open(&self) -> bool {
        matches!(self, Self::File(_) | Self::Folder(_))
    }

    fn description(&self) -> &'static str {
        match self {
            Self::Nothing => texts().path_ways,
            Self::File(_) => texts().path_is_file,
            Self::Folder(_) => texts().path_is_folder,
            Self::Missing => texts().path_missing,
        }
    }
}

impl StartScreen {
    const SECTION_SPACING: f32 = 14.0;
    const CARD_WIDTH: f32 = 760.0;
    const CARD_MARGIN: f32 = 24.0;
    const CARD_TOP_MARGIN: f32 = 32.0;
    const LANGUAGE_PICKER: &str = "language picker";
    const APPEARANCE_PICKER: &str = "appearance picker";

    /// The start card with the path that was open, so a file next to it is a small edit away.
    pub fn at(path: &Path) -> Self {
        Self {
            path: path.display().to_string(),
            ..Self::default()
        }
    }

    pub fn with_message(message: impl Into<String>) -> Self {
        let mut screen = Self::default();
        screen.status.info(message);
        screen
    }

    /// Opens what the command line names; naming a column or a recipe starts its review.
    pub fn launch(&mut self, options: &LaunchOptions) -> Option<Transition> {
        let csv = options.csv.as_ref()?;
        if csv.is_dir() {
            if options.names_the_review() {
                self.status
                    .error(anyhow::anyhow!(texts().column_needs_file));
                return None;
            }
            return self.open_folder(csv);
        }
        if !options.names_the_review() {
            return self.open_file(csv);
        }
        let mut screen = self.open(csv)?;
        let checks = screen.checks_mut();
        if let Some(column) = &options.column {
            let known = checks.opened.source.column_index(column);
            self.status.report(known)?;
            checks.choose(column);
        }
        if let Some(recipe) = options.recipe_path(&checks.opened.workspace) {
            checks.choose_recipe(recipe);
        }
        Some(match Box::new(screen).split() {
            Ok(review) => Transition::StartReview(Box::new(review)),
            Err(screen) => Transition::OpenFile(screen),
        })
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Transition> {
        let dropped = ui.input(|input| {
            input
                .raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf())
        });
        if let Some(path) = dropped {
            self.path = path.display().to_string();
        }
        let chosen = self.step_bar().show(ui);
        let opened = chosen.and_then(|target| self.open_target(target));
        let transition = CentralPanel::default()
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(Self::CARD_TOP_MARGIN);
                            Frame::group(ui.style())
                                .inner_margin(Self::CARD_MARGIN)
                                .show(ui, |ui| {
                                    ui.set_width(Self::CARD_WIDTH);
                                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                        self.contents(ui)
                                    })
                                    .inner
                                })
                                .inner
                        })
                        .inner
                    })
                    .inner
            })
            .inner;
        opened.or(transition)
    }

    /// Opens what the path names; there is no step to go back to from here.
    fn step_bar(&self) -> StepBar<StartTarget> {
        let target = StartTarget::of(&self.path);
        let note = target.description();
        let openable = target.can_open();
        StepBar::new(note).primary(
            StepMove::new(texts().open_path, target)
                .recommended(openable)
                .enabled(openable),
        )
    }

    fn contents(&mut self, ui: &mut Ui) -> Option<Transition> {
        ui.horizontal(|ui| {
            ui.heading(RichText::new(language::APP_NAME).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.language_picker(ui);
                ui.separator();
                self.appearance_picker(ui);
            });
        });
        ui.label(texts().tagline);
        let practice = ui
            .horizontal(|ui| {
                ui.weak(texts().new_here);
                ui.link(texts().try_practice)
                    .on_hover_text(texts().try_practice_hint)
                    .clicked()
            })
            .inner;
        if practice {
            return self
                .status
                .report(Practice::start())
                .map(|review| Transition::StartReview(Box::new(review)));
        }
        ui.add_space(Self::SECTION_SPACING);
        let reopened = self.reopen_from_card(ui);
        ui.horizontal(|ui| {
            ui.add(StepBadge(1));
            ui.heading(texts().csv_step);
        });
        let opened = reopened.or(self.target_choice(ui));
        ui.add_space(Self::SECTION_SPACING);
        ui.horizontal(|ui| {
            ui.add(StepBadge(2));
            ui.weak(texts().then_columns);
        });
        opened
    }

    /// The path to start with, typed, pasted, dropped or chosen in a dialog; Enter in the field
    /// or the step bar's Open starts with it.
    fn target_choice(&mut self, ui: &mut Ui) -> Option<Transition> {
        let field = ui.add(
            TextEdit::singleline(&mut self.path)
                .hint_text(texts().path_placeholder)
                .desired_width(f32::INFINITY),
        );
        let entered = entered(&field, ui);
        let picked = ui
            .horizontal(|ui| {
                let start = Path::new(self.path.trim());
                let file = FileChoice::OpenCsv
                    .button(texts().choose_file)
                    .hint(texts().choose_file_hint)
                    .show(ui, start);
                let folder = FileChoice::Folder
                    .button(texts().choose_folder)
                    .hint(texts().choose_folder_hint)
                    .show(ui, start);
                file.or(folder)
            })
            .inner;
        if let Some(path) = picked.and_then(|picked| self.status.report(picked)) {
            self.path = path.display().to_string();
        }
        let target = StartTarget::of(&self.path);
        if let StartTarget::Missing = target {
            InlineError(Some(texts().path_missing)).show(ui);
        }
        if entered && target.can_open() {
            return self.open_target(target);
        }
        None
    }

    /// Switches the interface at once and remembers the choice for the next start.
    fn language_picker(&mut self, ui: &mut Ui) {
        let current = Language::current();
        let mut chosen = current;
        ComboBox::from_id_salt(Self::LANGUAGE_PICKER)
            .selected_text(current.name())
            .show_ui(ui, |ui| {
                for language in Language::ALL {
                    ui.selectable_value(&mut chosen, language, language.name());
                }
            });
        ui.label(texts().language);
        if chosen != current {
            chosen.select();
            self.status.report(Settings::remember_language(chosen));
        }
    }

    /// Switches between light and dark at once and remembers the choice for the next start.
    fn appearance_picker(&mut self, ui: &mut Ui) {
        let current = Appearance::current(ui.ctx());
        let mut chosen = current;
        ComboBox::from_id_salt(Self::APPEARANCE_PICKER)
            .selected_text(current.name())
            .show_ui(ui, |ui| {
                for appearance in Appearance::ALL {
                    ui.selectable_value(&mut chosen, appearance, appearance.name());
                }
            });
        ui.label(texts().appearance);
        if chosen != current {
            chosen.select(ui.ctx());
            self.status.report(Settings::remember_appearance(chosen));
        }
    }

    /// Shows how the last action went; a file that could not be opened as it was read is opened
    /// again as the fix chosen on the card says.
    fn reopen_from_card(&mut self, ui: &mut Ui) -> Option<Transition> {
        let Remedy::Act(fix) = self.status.show_offering(ui, &FileScreen::OPENING_OFFERS)? else {
            return None;
        };
        let reopened = FileScreen::reopen(Path::new(&self.path), fix)?;
        self.status
            .report(reopened)
            .map(|screen| Transition::OpenFile(Box::new(screen)))
    }

    fn open_target(&mut self, target: StartTarget) -> Option<Transition> {
        match target {
            StartTarget::File(path) => self.open_file(&path),
            StartTarget::Folder(path) => self.open_folder(&path),
            StartTarget::Nothing | StartTarget::Missing => None,
        }
    }

    fn open_file(&mut self, path: &Path) -> Option<Transition> {
        self.path = path.display().to_string();
        self.status.report(ReadingScreen::open(path))
    }

    fn open_folder(&mut self, directory: &Path) -> Option<Transition> {
        self.status
            .report(FolderScreen::open(directory))
            .map(|screen| Transition::OpenFolder(Box::new(screen)))
    }

    fn open(&mut self, path: &Path) -> Option<FileScreen> {
        self.path = path.display().to_string();
        self.status.report(FileScreen::open(path))
    }
}
