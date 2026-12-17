use crate::file_checks::FileChecks;
use crate::graphics::{Mark, StepBadge};
use crate::language::texts;
use crate::opened_csv::OpenedCsv;
use crate::review::ReviewScreen;
use eframe::egui::{Align, Label, Layout, RichText, Ui};
use splitter_core::ReplacingFile;
use std::path::{Path, PathBuf};

/// Something the person did in the practice review that a lesson may be waiting for.
pub enum Moment {
    Accepted { renamed: bool },
    Declined,
    Undone,
    PreviewFiltered,
    StepOpened,
    TestOpened,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lesson {
    Accept,
    Rename,
    Filter,
    Decline,
    Undo,
    Inspect,
    Test,
}

impl Lesson {
    const ALL: [Self; 7] = [
        Self::Accept,
        Self::Rename,
        Self::Filter,
        Self::Decline,
        Self::Undo,
        Self::Inspect,
        Self::Test,
    ];

    fn instruction(self) -> &'static str {
        match self {
            Self::Accept => texts().lesson_accept,
            Self::Rename => texts().lesson_rename,
            Self::Filter => texts().lesson_filter,
            Self::Decline => texts().lesson_decline,
            Self::Undo => texts().lesson_undo,
            Self::Inspect => texts().lesson_inspect,
            Self::Test => texts().lesson_test,
        }
    }

    fn is_learned_by(self, moment: &Moment) -> bool {
        matches!(
            (self, moment),
            (Self::Accept, Moment::Accepted { .. })
                | (Self::Rename, Moment::Accepted { renamed: true })
                | (Self::Filter, Moment::PreviewFiltered)
                | (Self::Decline, Moment::Declined)
                | (Self::Undo, Moment::Undone)
                | (Self::Inspect, Moment::StepOpened)
                | (Self::Test, Moment::TestOpened)
        )
    }
}

pub enum TutorialAction {
    EndPractice,
}

/// The lessons of the practice review; each is learned by doing it, in any order.
#[derive(Default)]
pub struct Tutorial {
    learned: Vec<Lesson>,
}

impl Tutorial {
    pub fn observe(&mut self, moment: &Moment) {
        for lesson in Lesson::ALL {
            if !self.learned.contains(&lesson) && lesson.is_learned_by(moment) {
                self.learned.push(lesson);
            }
        }
    }

    fn current(&self) -> Option<(usize, Lesson)> {
        Lesson::ALL
            .into_iter()
            .enumerate()
            .find(|(_, lesson)| !self.learned.contains(lesson))
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<TutorialAction> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.strong(texts().practice);
            for lesson in Lesson::ALL {
                let mark = if self.learned.contains(&lesson) {
                    Mark::Done
                } else if self.current().is_some_and(|(_, current)| current == lesson) {
                    Mark::Current
                } else {
                    Mark::Open
                };
                ui.add(mark);
            }
            ui.separator();
            if let Some((index, _)) = self.current() {
                ui.add(StepBadge(index + 1));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(texts().end_practice)
                    .on_hover_text(texts().end_practice_hint)
                    .clicked()
                {
                    action = Some(TutorialAction::EndPractice);
                }
                if let Some((_, lesson)) = self.current()
                    && ui.button(texts().skip_lesson).clicked()
                {
                    self.learned.push(lesson);
                }
                let instruction = self
                    .current()
                    .map_or(texts().practice_done, |(_, lesson)| lesson.instruction());
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(Label::new(RichText::new(instruction).strong()).wrap());
                });
            });
        });
        action
    }
}

/// A review of the bundled example data in a folder of its own, so nothing of the person's
/// files is touched.
pub struct Practice;

impl Practice {
    const FOLDER: &'static str = "splitter-practice";
    const CSV_FILE: &'static str = "processors_de.csv";
    const GOLD_FILE: &'static str = "processors_de.gold.csv";
    const CSV: &'static [u8] = include_bytes!("../../../examples/demo/processors_de.csv");
    const GOLD: &'static [u8] = include_bytes!("../../../examples/demo/processors_de.gold.csv");

    pub fn start() -> anyhow::Result<ReviewScreen> {
        let csv = Self::fresh_files()?;
        let mut file = FileChecks::new(OpenedCsv::open(&csv)?)?;
        file.wait_for_checks();
        file.select_next();
        let (session, recipe_path) = file.start_session(&[])?;
        Ok(ReviewScreen::new(session, file, recipe_path).practising())
    }

    fn fresh_files() -> anyhow::Result<PathBuf> {
        let folder = std::env::temp_dir().join(Self::FOLDER);
        if folder.exists() {
            std::fs::remove_dir_all(&folder)?;
        }
        std::fs::create_dir_all(&folder)?;
        Self::write(&folder, Self::GOLD_FILE, Self::GOLD)?;
        Self::write(&folder, Self::CSV_FILE, Self::CSV)
    }

    fn write(folder: &Path, name: &str, content: &[u8]) -> anyhow::Result<PathBuf> {
        let path = folder.join(name);
        ReplacingFile::write_all_to(&path, content)?;
        Ok(path)
    }
}
