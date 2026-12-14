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

    pub fn window_options() -> eframe::NativeOptions {
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size(Self::WINDOW_SIZE)
                .with_min_inner_size(Self::MIN_WINDOW_SIZE),
            ..Default::default()
        }
    }

    pub fn new(csv: Option<PathBuf>) -> Self {
        let start = match csv {
            Some(path) => StartScreen::opening(path),
            None => StartScreen::default(),
        };
        Self {
            screen: Screen::Start(Box::new(start)),
        }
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
