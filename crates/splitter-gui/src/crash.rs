use crate::language::texts;
use crate::settings::Settings;
use crate::widgets::primary_button;
use eframe::egui::{CentralPanel, CollapsingHeader, RichText, ScrollArea, Ui, ViewportCommand};
use splitter_core::ReplacingFile;
use std::any::Any;
use std::backtrace::Backtrace;
use std::cell::RefCell;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;

thread_local! {
    static PANIC_SITE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// A bug that would have closed the window: shown instead, with a report written to disk.
pub struct Crash {
    message: String,
    site: String,
    report: Option<PathBuf>,
}

/// What the person does after a crash.
pub enum AfterCrash {
    BackToStart,
}

impl Crash {
    const REPORT_FILE: &'static str = "crash-report.txt";
    const UNKNOWN: &'static str = "?";

    /// Remembers where a panic happened, for the crash window; the default hook still prints it.
    pub fn listen() {
        let print = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let location = info
                .location()
                .map_or(Self::UNKNOWN.to_string(), ToString::to_string);
            let site = format!("{location}\n{}", Backtrace::force_capture());
            PANIC_SITE.with(|recorded| *recorded.borrow_mut() = Some(site));
            print(info);
        }));
    }

    /// Runs one frame's drawing; a panic in it becomes a crash to show.
    pub fn guard(draw: impl FnOnce()) -> Option<Self> {
        let payload = panic::catch_unwind(AssertUnwindSafe(draw)).err()?;
        let site = PANIC_SITE
            .with(|recorded| recorded.borrow_mut().take())
            .unwrap_or_else(|| Self::UNKNOWN.to_string());
        Some(Self {
            message: Self::message(payload.as_ref()),
            site,
            report: None,
        })
    }

    /// The crash with its report written beside the settings, where it can be found later.
    pub fn recorded(mut self) -> Self {
        self.report = self.write_report();
        self
    }

    fn message(payload: &(dyn Any + Send)) -> String {
        if let Some(text) = payload.downcast_ref::<&str>() {
            text.to_string()
        } else if let Some(text) = payload.downcast_ref::<String>() {
            text.clone()
        } else {
            Self::UNKNOWN.to_string()
        }
    }

    fn details(&self) -> String {
        format!(
            "splitter {} crashed: {}\n{}",
            env!("CARGO_PKG_VERSION"),
            self.message,
            self.site
        )
    }

    fn write_report(&self) -> Option<PathBuf> {
        // A report that cannot be written leaves the window and Copy details.
        let path = Settings::folder()?.join(Self::REPORT_FILE);
        std::fs::create_dir_all(path.parent()?).ok()?;
        ReplacingFile::write_all_to(&path, self.details().as_bytes()).ok()?;
        Some(path)
    }

    pub fn show(&self, ui: &mut Ui) -> Option<AfterCrash> {
        CentralPanel::default()
            .show(ui, |ui| {
                ui.heading(texts().crash_title);
                ui.label(texts().crash_explanation);
                if let Some(report) = &self.report {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(texts().crash_report_written);
                        ui.monospace(report.display().to_string());
                    });
                }
                let after = ui
                    .horizontal(|ui| {
                        let back = ui.add(primary_button(ui, texts().back_to_start)).clicked();
                        if ui.button(texts().problems.copy_details).clicked() {
                            ui.ctx().copy_text(self.details());
                        }
                        if ui.button(texts().quit).clicked() {
                            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                        }
                        back.then_some(AfterCrash::BackToStart)
                    })
                    .inner;
                CollapsingHeader::new(texts().problems.details).show(ui, |ui| {
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.label(RichText::new(self.details()).monospace());
                    });
                });
                after
            })
            .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_while_drawing_becomes_a_crash_with_its_message() {
        let crash = Crash::guard(|| panic!("the column vanished")).expect("the panic is caught");
        assert_eq!(crash.message, "the column vanished");
        assert!(Crash::guard(|| {}).is_none());
    }
}
