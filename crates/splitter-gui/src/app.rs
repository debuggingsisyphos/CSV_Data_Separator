use crate::messages;
use crate::review::{FinishedReview, Leave, ReviewScreen};
use crate::start::StartScreen;
use clap::Parser;
use eframe::egui;
use splitter_core::Workspace;
use std::path::PathBuf;

/// What the command line asks for; naming a column or a recipe skips the start screen.
#[derive(Parser, Default)]
#[command(name = "splitter-gui", version, about = messages::ABOUT)]
pub struct LaunchOptions {
    #[arg(help = messages::HELP_CSV)]
    pub csv: Option<PathBuf>,
    #[arg(long, requires = "csv", help = messages::HELP_COLUMN)]
    pub column: Option<String>,
    #[arg(long, requires = "csv", conflicts_with = "name", help = messages::HELP_RECIPE_PATH)]
    pub recipe: Option<PathBuf>,
    #[arg(long, requires = "csv", help = messages::HELP_RECIPE_NAME)]
    pub name: Option<String>,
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
    StartReview(Box<ReviewScreen>),
    Leave(Leave),
}

enum Screen {
    Start(Box<StartScreen>),
    Review(Box<ReviewScreen>),
}

pub struct SplitterApp {
    screen: Screen,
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
        let mut start = StartScreen::default();
        let review = match launch {
            Ok(options) => start.launch(&options),
            Err(message) => {
                start.show_message(message);
                None
            }
        };
        let screen = match review {
            Some(review) => Screen::Review(Box::new(review)),
            None => Screen::Start(Box::new(start)),
        };
        Self { screen }
    }

    fn style(context: &egui::Context) {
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

    fn take_review(&mut self) -> Option<FinishedReview> {
        let screen = std::mem::replace(&mut self.screen, Screen::Start(Box::default()));
        match screen {
            Screen::Review(review) => Some(review.finish()),
            Screen::Start(start) => {
                self.screen = Screen::Start(start);
                None
            }
        }
    }
}

impl eframe::App for SplitterApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let transition = match &mut self.screen {
            Screen::Start(start) => start.show(ui),
            Screen::Review(review) => review.show(ui),
        };
        match transition {
            Some(Transition::StartReview(review)) => self.screen = Screen::Review(review),
            Some(Transition::Leave(leave)) => {
                if let Some(finished) = self.take_review() {
                    self.screen = Screen::Start(Box::new(StartScreen::after(finished, leave)));
                }
            }
            None => {}
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(Err(error)) = self.take_review().map(|finished| finished.summary) {
            eprintln!("{error:#}");
        }
    }
}
