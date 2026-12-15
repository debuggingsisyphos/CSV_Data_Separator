use crate::review::{FinishedReview, ReviewScreen};
use crate::start::StartScreen;
use eframe::egui;
use std::path::PathBuf;

pub enum Transition {
    StartReview(Box<ReviewScreen>),
    FinishReview,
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

    pub fn new(context: &egui::Context, csv: Option<PathBuf>) -> Self {
        Self::style(context);
        let start = match csv {
            Some(path) => StartScreen::opening(path),
            None => StartScreen::default(),
        };
        Self {
            screen: Screen::Start(Box::new(start)),
        }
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
            Some(Transition::FinishReview) => {
                if let Some(finished) = self.take_review() {
                    self.screen = Screen::Start(Box::new(StartScreen::after(finished)));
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
