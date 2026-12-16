use crate::language::texts;
use crate::widgets::entered;
use eframe::egui::{Button, Context, TextEdit, Ui};
use log::{Level, LevelFilter, Log, Metadata, Record};
use std::cell::RefCell;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What the person is asked to choose in the system's dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileChoice {
    OpenCsv,
    SaveCsv,
    OpenRecipe,
    SaveRecipe,
    Folder,
}

impl FileChoice {
    const CSV_EXTENSIONS: [&'static str; 3] = ["csv", "tsv", "txt"];
    const RECIPE_EXTENSIONS: [&'static str; 1] = ["toml"];
    const FIELD_WIDTH: f32 = 520.0;

    /// A path field with a Browse… button; true when a path was entered or chosen.
    pub fn field(self, ui: &mut Ui, path: &mut String) -> Result<bool, DialogUnavailable> {
        ui.horizontal(|ui| {
            let edit = ui.add(TextEdit::singleline(path).desired_width(Self::FIELD_WIDTH));
            let browsed = self
                .button(texts().browse)
                .show(ui, Path::new(path.as_str()));
            match browsed {
                Some(Ok(chosen)) => {
                    *path = chosen.display().to_string();
                    Ok(true)
                }
                Some(Err(unavailable)) => Err(unavailable),
                None => Ok(entered(&edit, ui)),
            }
        })
        .inner
    }

    pub fn button(self, label: &str) -> DialogButton<'_> {
        DialogButton {
            choice: self,
            label,
            hint: None,
        }
    }

    fn ask(self, start: &Path) -> Result<Option<PathBuf>, DialogUnavailable> {
        DialogFailures::forget();
        let chosen = self.dialog(start);
        match (chosen, DialogFailures::take()) {
            (Some(chosen), _) => Ok(Some(chosen)),
            (None, Some(cause)) => Err(DialogUnavailable { cause }),
            (None, None) => Ok(None),
        }
    }

    fn dialog(self, start: &Path) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new();
        let directory = if start.is_dir() {
            Some(start)
        } else {
            start.parent().filter(|directory| directory.is_dir())
        };
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        let file_name = start.file_name().filter(|_| !start.is_dir());
        if let Some(name) = file_name.filter(|_| self != Self::Folder) {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        let csv =
            |dialog: rfd::FileDialog| dialog.add_filter(texts().csv_files, &Self::CSV_EXTENSIONS);
        let recipe = |dialog: rfd::FileDialog| {
            dialog.add_filter(texts().recipe_files, &Self::RECIPE_EXTENSIONS)
        };
        match self {
            Self::OpenCsv => csv(dialog).pick_file(),
            Self::SaveCsv => csv(dialog).save_file(),
            Self::OpenRecipe => recipe(dialog).pick_file(),
            Self::SaveRecipe => recipe(dialog).save_file(),
            Self::Folder => dialog.pick_folder(),
        }
    }
}

/// A button that opens the system's dialog beside the window, which keeps drawing meanwhile.
pub struct DialogButton<'a> {
    choice: FileChoice,
    label: &'a str,
    hint: Option<&'a str>,
}

impl<'a> DialogButton<'a> {
    pub fn hint(self, hint: &'a str) -> Self {
        Self {
            hint: Some(hint),
            ..self
        }
    }

    /// The chosen path once the dialog is closed; nothing while it is open or after Cancel.
    pub fn show(self, ui: &mut Ui, start: &Path) -> Option<Result<PathBuf, DialogUnavailable>> {
        let id = ui.scope_id().with((self.choice, self.label));
        let open: Option<OpenDialog> = ui.data(|data| data.get_temp(id));
        let Some(open) = open else {
            let mut response = ui.button(self.label);
            if let Some(hint) = self.hint {
                response = response.on_hover_text(hint);
            }
            if response.clicked() {
                let open = OpenDialog::start(self.choice, start.to_path_buf(), ui.ctx().clone());
                ui.data_mut(|data| data.insert_temp(id, open));
            }
            return None;
        };
        ui.add_enabled(false, Button::new(self.label))
            .on_disabled_hover_text(texts().dialog_open);
        let outcome = open.take()?;
        ui.data_mut(|data| data.remove::<OpenDialog>(id));
        outcome.transpose()
    }
}

/// A dialog that is open; the thread that shows it hands over the outcome and wakes the window.
#[derive(Clone, Default)]
struct OpenDialog(Arc<Mutex<Option<DialogOutcome>>>);

type DialogOutcome = Result<Option<PathBuf>, DialogUnavailable>;

impl OpenDialog {
    const NEVER_POISONED: &'static str = "a dialog thread never panics holding the lock";

    fn start(choice: FileChoice, start: PathBuf, window: Context) -> Self {
        let open = Self::default();
        let handed_over = open.clone();
        let ask = move || {
            handed_over.hand_over(choice.ask(&start));
            window.request_repaint();
        };
        if cfg!(target_os = "macos") {
            ask();
        } else {
            std::thread::spawn(ask);
        }
        open
    }

    fn hand_over(&self, outcome: DialogOutcome) {
        *self.0.lock().expect(Self::NEVER_POISONED) = Some(outcome);
    }

    fn take(&self) -> Option<DialogOutcome> {
        self.0.lock().expect(Self::NEVER_POISONED).take()
    }
}

/// The system had no dialog to show, so nothing could be chosen.
#[derive(Debug, Clone)]
pub struct DialogUnavailable {
    cause: String,
}

impl fmt::Display for DialogUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} {} ({})",
            texts().dialog_unavailable,
            texts().dialog_unavailable_fix,
            self.cause
        )
    }
}

impl std::error::Error for DialogUnavailable {}

/// Catches what the dialog library logs when it could show no dialog: it then returns nothing,
/// exactly as after Cancel. The library warns when it moves on to another way of showing one, so
/// only an error after its last warning means that no way was left.
pub struct DialogFailures;

static DIALOG_FAILURES: DialogFailures = DialogFailures;

thread_local! {
    static LAST_FAILURE: RefCell<Option<String>> = const { RefCell::new(None) };
}

impl DialogFailures {
    const DIALOG_LIBRARY: &'static str = "rfd";

    /// Without it, a missing dialog looks like Cancel.
    pub fn listen() {
        if log::set_logger(&DIALOG_FAILURES).is_ok() {
            log::set_max_level(LevelFilter::Warn);
        }
    }

    fn forget() {
        LAST_FAILURE.with(|failure| failure.borrow_mut().take());
    }

    fn take() -> Option<String> {
        LAST_FAILURE.with(|failure| failure.borrow_mut().take())
    }
}

impl Log for DialogFailures {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= Level::Warn && metadata.target().starts_with(Self::DIALOG_LIBRARY)
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let failure = (record.level() == Level::Error).then(|| record.args().to_string());
        LAST_FAILURE.with(|last| *last.borrow_mut() = failure);
    }

    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library_logs(level: Level, message: &str) {
        DIALOG_FAILURES.log(
            &Record::builder()
                .level(level)
                .target(DialogFailures::DIALOG_LIBRARY)
                .args(format_args!("{message}"))
                .build(),
        );
    }

    #[test]
    fn nothing_logged_means_the_person_cancelled() {
        DialogFailures::forget();
        assert_eq!(DialogFailures::take(), None);
    }

    #[test]
    fn a_way_that_failed_before_one_that_worked_is_no_failure() {
        DialogFailures::forget();
        library_logs(Level::Error, "no session bus");
        library_logs(Level::Warn, "using zenity fallback");
        assert_eq!(DialogFailures::take(), None);
    }

    #[test]
    fn an_error_after_the_last_fallback_is_the_failure() {
        DialogFailures::forget();
        library_logs(Level::Error, "no session bus");
        library_logs(Level::Warn, "using zenity fallback");
        library_logs(Level::Error, "zenity not found");
        assert_eq!(DialogFailures::take().as_deref(), Some("zenity not found"));
    }

    #[test]
    fn other_libraries_are_not_listened_to() {
        DialogFailures::forget();
        DIALOG_FAILURES.log(
            &Record::builder()
                .level(Level::Error)
                .target("winit")
                .args(format_args!("unrelated"))
                .build(),
        );
        assert_eq!(DialogFailures::take(), None);
    }
}
