use crate::crash::{AfterCrash, Crash};
use crate::file_screen::FileScreen;
use crate::folder_screen::FolderScreen;
use crate::language::{Language, texts};
use crate::reading_screen::ReadingScreen;
use crate::review::{FinishedReview, Leave, ReviewScreen};
use crate::start::StartScreen;
use clap::Parser;
use eframe::egui;
use splitter_core::Workspace;
use std::path::{Path, PathBuf};

/// What the command line asks for; naming a column or a recipe skips the start screen.
#[derive(Parser, Default)]
#[command(name = "splitter-gui", version, about = texts().about)]
pub struct LaunchOptions {
    #[arg(help = texts().help_csv)]
    pub csv: Option<PathBuf>,
    #[arg(long, requires = "csv", help = texts().help_column)]
    pub column: Option<String>,
    #[arg(long, requires = "csv", conflicts_with = "name", help = texts().help_recipe_path)]
    pub recipe: Option<PathBuf>,
    #[arg(long, requires = "csv", help = texts().help_recipe_name)]
    pub name: Option<String>,
    #[arg(long, help = texts().help_language)]
    pub language: Option<Language>,
}

impl LaunchOptions {
    pub fn read() -> Result<Self, String> {
        Self::try_parse().map_err(|error| error.to_string())
    }

    pub fn names_the_review(&self) -> bool {
        self.column.is_some() || self.recipe.is_some() || self.name.is_some()
    }

    pub fn recipe_path(&self, workspace: &Workspace) -> Option<PathBuf> {
        self.recipe
            .clone()
            .or_else(|| self.name.as_deref().map(|name| workspace.recipe_path(name)))
    }
}

pub enum Transition {
    OpenFolder(Box<FolderScreen>),
    CloseFolder,
    ReadFile(Box<ReadingScreen>),
    RevisitReading,
    OpenFile(Box<FileScreen>),
    CloseFile,
    NextFile,
    SplitColumn,
    StartReview(Box<ReviewScreen>),
    Leave(Leave),
}

enum Screen {
    Start(Box<StartScreen>),
    Folder(Box<FolderScreen>),
    Reading(Box<ReadingScreen>),
    File(Box<FileScreen>),
    Review(Box<ReviewScreen>),
}

/// The screen shown, and the folder being worked through while one of its files is open.
pub struct SplitterApp {
    screen: Screen,
    folder: Option<Box<FolderScreen>>,
    crash: Option<Crash>,
}

impl SplitterApp {
    const WINDOW_SIZE: [f32; 2] = [1360.0, 900.0];
    const MIN_WINDOW_SIZE: [f32; 2] = [960.0, 640.0];
    const SMALL_TEXT: f32 = 11.5;
    const BODY_TEXT: f32 = 14.5;
    const MONOSPACE_TEXT: f32 = 13.5;
    const HEADING_TEXT: f32 = 20.0;
    const WEAK_TEXT_ALPHA: f32 = 0.8;
    const DARK_ACCENT: egui::Color32 = egui::Color32::from_rgb(38, 110, 172);

    pub fn window_options() -> eframe::NativeOptions {
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size(Self::WINDOW_SIZE)
                .with_min_inner_size(Self::MIN_WINDOW_SIZE),
            ..Default::default()
        }
    }

    pub fn new(context: &egui::Context, launch: Result<LaunchOptions, String>) -> Self {
        Self::style(context);
        let mut app = Self {
            screen: Screen::Start(Box::default()),
            folder: None,
            crash: None,
        };
        match launch {
            Ok(options) => {
                let mut start = StartScreen::default();
                let transition = start.launch(&options);
                app.screen = Screen::Start(Box::new(start));
                app.follow(transition);
            }
            Err(message) => {
                app.screen = Screen::Start(Box::new(StartScreen::with_message(message)))
            }
        }
        app
    }

    /// The interface font lacks some arrows and triangles; the monospace font draws them.
    fn fonts() -> egui::FontDefinitions {
        let mut fonts = egui::FontDefinitions::default();
        let monospace = fonts.families[&egui::FontFamily::Monospace]
            .first()
            .cloned();
        if let (Some(monospace), Some(proportional)) = (
            monospace,
            fonts.families.get_mut(&egui::FontFamily::Proportional),
        ) {
            proportional.push(monospace);
        }
        fonts
    }

    fn style(context: &egui::Context) {
        context.set_fonts(Self::fonts());
        context.options_mut(|options| options.theme_preference = egui::ThemePreference::System);
        context.all_styles_mut(|style| {
            for (text_style, font) in style.text_styles.iter_mut() {
                font.size = match text_style {
                    egui::TextStyle::Small => Self::SMALL_TEXT,
                    egui::TextStyle::Monospace => Self::MONOSPACE_TEXT,
                    egui::TextStyle::Heading => Self::HEADING_TEXT,
                    _ => Self::BODY_TEXT,
                };
            }
            style.visuals.weak_text_alpha = Self::WEAK_TEXT_ALPHA;
        });
        context.style_mut_of(egui::Theme::Dark, |style| {
            style.visuals.selection.bg_fill = Self::DARK_ACCENT;
        });
    }

    fn take_screen(&mut self) -> Screen {
        std::mem::replace(&mut self.screen, Screen::Start(Box::default()))
    }

    fn take_review(&mut self) -> Option<FinishedReview> {
        match self.take_screen() {
            Screen::Review(review) => Some(review.finish()),
            other => {
                self.screen = other;
                None
            }
        }
    }

    fn follow(&mut self, transition: Option<Transition>) {
        let Some(transition) = transition else {
            return;
        };
        self.screen = match transition {
            Transition::OpenFolder(folder) => {
                self.folder = None;
                Screen::Folder(folder)
            }
            Transition::CloseFolder => {
                self.folder = None;
                Screen::Start(Box::new(self.start_at_open_path()))
            }
            Transition::ReadFile(reading) => {
                self.keep_folder_of(reading.path());
                Screen::Reading(reading)
            }
            Transition::RevisitReading => match self.take_screen() {
                Screen::File(file) => Screen::Reading(Box::new(ReadingScreen::revisit(file))),
                other => other,
            },
            Transition::OpenFile(file) => {
                self.keep_folder_of(file.path());
                Screen::File(file)
            }
            Transition::CloseFile => match self.folder.take() {
                Some(mut folder) => {
                    folder.refresh();
                    Screen::Folder(folder)
                }
                None => Screen::Start(Box::new(self.start_at_open_path())),
            },
            Transition::NextFile => self.next_file(),
            Transition::StartReview(review) => Screen::Review(review),
            Transition::SplitColumn => match self.take_screen() {
                Screen::File(file) => match file.split() {
                    Ok(review) => Screen::Review(Box::new(review)),
                    Err(file) => Screen::File(file),
                },
                other => other,
            },
            Transition::Leave(leave) => match self.take_review() {
                Some(_) if matches!(leave, Leave::EndPractice) => {
                    Screen::Start(Box::new(StartScreen::with_message(texts().practice_ended)))
                }
                Some(finished) => Screen::File(Box::new(FileScreen::after(finished, leave))),
                None => self.take_screen(),
            },
        };
    }
}

impl SplitterApp {
    /// Keeps the folder shown, or kept, while one of its files is open; forgets it otherwise.
    fn keep_folder_of(&mut self, path: &Path) {
        if let Screen::Folder(folder) = self.take_screen() {
            self.folder = Some(folder);
        }
        if !self
            .folder
            .as_ref()
            .is_some_and(|folder| folder.folder().contains(path))
        {
            self.folder = None;
        }
    }

    fn start_at_open_path(&self) -> StartScreen {
        match &self.screen {
            Screen::Folder(folder) => StartScreen::at(&folder.folder().directory),
            Screen::Reading(reading) => StartScreen::at(reading.path()),
            Screen::File(file) => StartScreen::at(file.path()),
            Screen::Start(_) | Screen::Review(_) => StartScreen::default(),
        }
    }

    /// Opens the folder's next file to accept, or shows the folder when none is left.
    fn next_file(&mut self) -> Screen {
        let current = self.take_screen();
        let (Screen::File(file), Some(folder)) = (&current, self.folder.as_mut()) else {
            return current;
        };
        match folder.open_next(file.path()) {
            Some(Transition::ReadFile(reading)) => Screen::Reading(reading),
            Some(Transition::OpenFile(next)) => Screen::File(next),
            _ => Screen::Folder(self.folder.take().expect("the folder was just used")),
        }
    }
}

impl eframe::App for SplitterApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(crash) = &self.crash {
            if let Some(AfterCrash::BackToStart) = crash.show(ui) {
                self.screen = Screen::Start(Box::default());
                self.folder = None;
                self.crash = None;
            }
            return;
        }
        self.crash = Crash::guard(|| self.show_screen(ui)).map(Crash::recorded);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(Err(error)) = self.take_review().map(|finished| finished.summary) {
            eprintln!("{error:#}");
        }
    }
}

impl SplitterApp {
    fn show_screen(&mut self, ui: &mut egui::Ui) {
        let transition = match &mut self.screen {
            Screen::Start(start) => start.show(ui),
            Screen::Folder(folder) => folder.show(ui),
            Screen::Reading(reading) => {
                reading.show(ui, self.folder.as_deref().map(FolderScreen::folder))
            }
            Screen::File(file) => file.show(ui, self.folder.as_deref().map(FolderScreen::folder)),
            Screen::Review(review) => review.show(ui),
        };
        self.follow(transition);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const DEMO: &[u8] = include_bytes!("../../../examples/demo/processors_de.csv");
    const DEMO_NAME: &str = "processors.csv";
    const TEXT_COLUMN: &str = "Bezeichnung";
    const WORKBOOK_START: &[u8] = b"PK\x03\x04 a zipped workbook";

    /// The window drawn without a screen, frame by frame, so its paths can be walked in tests.
    struct Headless {
        context: egui::Context,
        app: SplitterApp,
    }

    impl Headless {
        const FRAMES_TO_SETTLE: usize = 40;
        const PAUSE_BETWEEN_FRAMES: Duration = Duration::from_millis(25);

        fn launched(options: LaunchOptions) -> Self {
            let context = egui::Context::default();
            let app = SplitterApp::new(&context, Ok(options));
            let mut window = Self { context, app };
            window.settle();
            window
        }

        fn opening(path: &Path) -> Self {
            Self::launched(LaunchOptions {
                csv: Some(path.to_path_buf()),
                ..LaunchOptions::default()
            })
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let [width, height] = SplitterApp::WINDOW_SIZE;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, height),
                )),
                events,
                ..egui::RawInput::default()
            };
            let mut drawn = self.context.run_ui(input, |ui| self.app.show_screen(ui));
            drawn.textures_delta.clear();
        }

        /// Draws frames while the work started in the background comes in.
        fn settle(&mut self) {
            for _ in 0..Self::FRAMES_TO_SETTLE {
                self.frame(Vec::new());
                std::thread::sleep(Self::PAUSE_BETWEEN_FRAMES);
            }
        }

        fn press(&mut self, key: egui::Key) {
            let event = |pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![event(true)]);
            self.frame(vec![event(false)]);
            self.settle();
        }
    }

    fn demo_in(folder: &Path) -> PathBuf {
        let path = folder.join(DEMO_NAME);
        std::fs::write(&path, DEMO).unwrap();
        path
    }

    #[test]
    fn the_start_screen_is_drawn() {
        let window = Headless::launched(LaunchOptions::default());
        assert!(matches!(window.app.screen, Screen::Start(_)));
    }

    #[test]
    fn a_file_opens_on_its_reading_and_enter_goes_on_to_its_columns() {
        let folder = tempfile::tempdir().unwrap();
        let mut window = Headless::opening(&demo_in(folder.path()));
        assert!(matches!(window.app.screen, Screen::Reading(_)));
        window.press(egui::Key::Enter);
        assert!(matches!(window.app.screen, Screen::File(_)));
    }

    #[test]
    fn a_named_column_starts_its_review() {
        let folder = tempfile::tempdir().unwrap();
        let window = Headless::launched(LaunchOptions {
            csv: Some(demo_in(folder.path())),
            column: Some(TEXT_COLUMN.to_string()),
            ..LaunchOptions::default()
        });
        assert!(matches!(window.app.screen, Screen::Review(_)));
    }

    #[test]
    fn a_folder_opens_on_its_files() {
        let folder = tempfile::tempdir().unwrap();
        demo_in(folder.path());
        let window = Headless::opening(folder.path());
        assert!(matches!(window.app.screen, Screen::Folder(_)));
    }

    #[test]
    fn a_workbook_opens_on_its_reading_where_the_problem_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let workbook = folder.path().join("delivery.csv");
        std::fs::write(&workbook, WORKBOOK_START).unwrap();
        let mut window = Headless::opening(&workbook);
        assert!(matches!(window.app.screen, Screen::Reading(_)));
        window.press(egui::Key::Enter);
        assert!(matches!(window.app.screen, Screen::Reading(_)));
    }
}
