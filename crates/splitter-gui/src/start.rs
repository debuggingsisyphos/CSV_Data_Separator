use crate::app::{LaunchOptions, Transition};
use crate::file_dialog::FileChoice;
use crate::file_screen::FileScreen;
use crate::folder_screen::FolderScreen;
use crate::graphics::StepBadge;
use crate::language::{self, Language, texts};
use crate::notices::{InlineError, StatusLine};
use crate::settings::Settings;
use crate::tutorial::Practice;
use crate::widgets::{entered, primary_button};
use eframe::egui::{
    Align, CentralPanel, ComboBox, Frame, Key, Layout, RichText, ScrollArea, TextEdit, Ui,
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
    const OPEN_KEY: Key = Key::Enter;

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
        let mut screen = self.open(csv)?;
        let checks = screen.checks_mut();
        if let Some(column) = &options.column {
            let known = checks.opened.source.column_index(column);
            self.status.report(known)?;
            checks.select(column);
        }
        if let Some(recipe) = options.recipe_path(&checks.opened.workspace) {
            checks.choose_recipe(recipe);
        }
        if !options.names_the_review() {
            return Some(Transition::OpenFile(Box::new(screen)));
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
        CentralPanel::default()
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
            .inner
    }

    fn contents(&mut self, ui: &mut Ui) -> Option<Transition> {
        ui.horizontal(|ui| {
            ui.heading(RichText::new(language::APP_NAME).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.language_picker(ui)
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
        self.status.show(ui);
        ui.horizontal(|ui| {
            ui.add(StepBadge(1));
            ui.heading(texts().csv_step);
        });
        let opened = self.target_choice(ui);
        ui.add_space(Self::SECTION_SPACING);
        ui.horizontal(|ui| {
            ui.add(StepBadge(2));
            ui.weak(texts().then_columns);
        });
        opened
    }

    /// The path to start with, typed, pasted, dropped or chosen in a dialog; Open starts with it.
    fn target_choice(&mut self, ui: &mut Ui) -> Option<Transition> {
        let openable = StartTarget::of(&self.path).can_open();
        let (entered, clicked) = ui
            .horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let open =
                        primary_button(ui, texts().open_path).shortcut_text(Self::OPEN_KEY.name());
                    let clicked = ui.add_enabled(openable, open).clicked();
                    let field = ui.add(
                        TextEdit::singleline(&mut self.path)
                            .hint_text(texts().path_placeholder)
                            .desired_width(f32::INFINITY),
                    );
                    (entered(&field, ui), clicked)
                })
                .inner
            })
            .inner;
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
        match target {
            StartTarget::Missing => InlineError(Some(texts().path_missing)).show(ui),
            _ => {
                ui.weak(target.description());
            }
        }
        if (clicked || entered) && target.can_open() {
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

    fn open_target(&mut self, target: StartTarget) -> Option<Transition> {
        match target {
            StartTarget::File(path) => self.open_file(&path),
            StartTarget::Folder(path) => self.open_folder(&path),
            StartTarget::Nothing | StartTarget::Missing => None,
        }
    }

    fn open_file(&mut self, path: &Path) -> Option<Transition> {
        self.open(path)
            .map(|screen| Transition::OpenFile(Box::new(screen)))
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
