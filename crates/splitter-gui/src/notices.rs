use crate::file_dialog::{DialogUnavailable, FileChoice};
use crate::language::{self, texts};
use eframe::egui::{
    Align, Align2, Area, CollapsingHeader, Color32, Context, Frame, Id, Layout, Order, RichText,
    Stroke, Ui, Vec2,
};
use splitter_core::{Fix, Location, Problem, ProblemReport};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::time::Duration;

enum Notice {
    Info(String),
    Problem(ProblemReport),
    /// An error the core does not know, in the words it came with.
    Error(String),
}

/// What a screen can do about a problem; the card shows it as a button beside the fix.
#[derive(Clone, Copy)]
pub enum Offer {
    Act(Fix),
    ChooseFile(Fix, FileChoice),
    /// Reading the file again from the header row the problem proposes, whichever it is.
    ReadFromProposedRow,
}

impl Offer {
    fn answers(self, fix: Fix) -> bool {
        match self {
            Self::Act(offered) | Self::ChooseFile(offered, _) => offered == fix,
            Self::ReadFromProposedRow => matches!(fix, Fix::ReadFromHeaderRow(_)),
        }
    }

    /// The button for the problem's own fix, which carries the problem's particulars.
    fn button(self, ui: &mut Ui, start: &Path, fix: Fix) -> Option<CardAction> {
        let label = texts().problems.button(fix);
        match self {
            Self::Act(_) | Self::ReadFromProposedRow => ui
                .button(label)
                .clicked()
                .then_some(CardAction::Remedy(Remedy::Act(fix))),
            Self::ChooseFile(_, choice) => match choice.button(&label).show(ui, start)? {
                Ok(path) => Some(CardAction::Remedy(Remedy::FileChosen(path))),
                Err(unavailable) => Some(CardAction::DialogFailed(unavailable)),
            },
        }
    }
}

/// The fix the person chose on a card.
pub enum Remedy {
    Act(Fix),
    FileChosen(PathBuf),
}

enum CardAction {
    Dismiss,
    Remedy(Remedy),
    DialogFailed(DialogUnavailable),
}

/// The line under a screen's controls that tells how the last action went. A problem stays as a
/// card until it is dismissed or the next action succeeds.
#[derive(Default)]
pub struct StatusLine {
    notice: Option<Notice>,
}

impl StatusLine {
    pub fn info(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice::Info(text.into()));
    }

    pub fn error(&mut self, error: impl Into<anyhow::Error>) {
        let error = error.into();
        let notice = match ProblemReport::of(error.as_ref()) {
            Some(report) => Notice::Problem(report),
            None => Notice::Error(format!("{error:#}")),
        };
        self.notice = Some(notice);
    }

    /// A problem found on the side, such as a warning about the file just opened.
    pub fn problem(&mut self, problem: Problem) {
        self.notice = Some(Notice::Problem(problem.into()));
    }

    pub fn clear(&mut self) {
        self.notice = None;
    }

    pub fn report<T, E: Into<anyhow::Error>>(&mut self, result: Result<T, E>) -> Option<T> {
        result.map_err(|error| self.error(error)).ok()
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.show_offering(ui, &[]);
    }

    /// Shows the notice; a problem's card offers the given fixes as buttons where they apply.
    pub fn show_offering(&mut self, ui: &mut Ui, offers: &[Offer]) -> Option<Remedy> {
        let action = match &self.notice {
            None => None,
            Some(Notice::Info(text)) => Self::info_line(ui, text),
            Some(Notice::Problem(report)) => ProblemCard { report, offers }.show(ui),
            Some(Notice::Error(text)) => {
                let color = ui.visuals().error_fg_color;
                Card::show(ui, color, |ui| {
                    ui.label(RichText::new(text).color(color));
                    None
                })
            }
        };
        match action? {
            CardAction::Dismiss => {
                self.clear();
                None
            }
            CardAction::Remedy(remedy) => Some(remedy),
            CardAction::DialogFailed(unavailable) => {
                self.error(unavailable);
                None
            }
        }
    }

    fn info_line(ui: &mut Ui, text: &str) -> Option<CardAction> {
        ui.horizontal_wrapped(|ui| {
            let dismissed = ui.small_button(language::DISMISS).clicked();
            ui.label(RichText::new(text).strong());
            dismissed.then_some(CardAction::Dismiss)
        })
        .inner
    }
}

/// The frame every problem is shown in, with its dismiss button.
struct Card;

impl Card {
    const STROKE_WIDTH: f32 = 1.0;
    const MARGIN: i8 = 8;
    const CORNER_RADIUS: u8 = 4;
    const SPACE_BELOW: f32 = 6.0;

    fn show(
        ui: &mut Ui,
        color: Color32,
        contents: impl FnOnce(&mut Ui) -> Option<CardAction>,
    ) -> Option<CardAction> {
        let action = Frame::new()
            .stroke(Stroke::new(Self::STROKE_WIDTH, color))
            .corner_radius(Self::CORNER_RADIUS)
            .inner_margin(Self::MARGIN)
            .show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let dismissed = ui.small_button(language::DISMISS).clicked();
                    let action = ui.with_layout(Layout::top_down(Align::Min), contents).inner;
                    dismissed.then_some(CardAction::Dismiss).or(action)
                })
                .inner
            })
            .inner;
        ui.add_space(Self::SPACE_BELOW);
        action
    }
}

/// A problem of the core: what happened and where, what to do, and the details folded away.
struct ProblemCard<'a> {
    report: &'a ProblemReport,
    offers: &'a [Offer],
}

impl ProblemCard<'_> {
    fn show(&self, ui: &mut Ui) -> Option<CardAction> {
        let problem = &self.report.problem;
        let color = if problem.kind.is_warning() {
            ui.visuals().warn_fg_color
        } else {
            ui.visuals().error_fg_color
        };
        Card::show(ui, color, |ui| {
            let words = &texts().problems;
            ui.label(
                RichText::new(words.summary(problem.kind))
                    .strong()
                    .color(color),
            );
            if let Some(location) = &problem.location {
                ui.monospace(words.location(location));
            }
            if let Some(cause) = &problem.cause {
                ui.weak(cause);
            }
            let action = self.fixes(ui);
            self.details(ui);
            action
        })
    }

    fn fixes(&self, ui: &mut Ui) -> Option<CardAction> {
        let words = &texts().problems;
        let fixes = &self.report.problem.fixes;
        if fixes.is_empty() {
            return None;
        }
        ui.strong(words.what_to_do);
        let mut action = None;
        for fix in fixes {
            ui.horizontal_wrapped(|ui| {
                ui.label(words.advice(*fix));
                let offer = self.offers.iter().find(|offer| offer.answers(*fix));
                if let Some(offer) = offer {
                    action = action
                        .take()
                        .or(offer.button(ui, &self.start_folder(), *fix));
                }
            });
        }
        action
    }

    /// Where a file dialog opened from the card starts: beside the file the problem is about.
    fn start_folder(&self) -> PathBuf {
        match &self.report.problem.location {
            Some(Location::File { path, .. }) => {
                path.parent().map(Path::to_path_buf).unwrap_or_default()
            }
            _ => PathBuf::new(),
        }
    }

    fn details(&self, ui: &mut Ui) {
        let words = &texts().problems;
        CollapsingHeader::new(words.details)
            .id_salt("problem_details")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.weak(words.error_code);
                    ui.monospace(self.report.problem.kind.name());
                });
                for circumstance in &self.report.circumstances {
                    ui.weak(circumstance);
                }
                if ui
                    .button(words.copy_details)
                    .on_hover_text(words.copy_details_hint)
                    .clicked()
                {
                    ui.ctx().copy_text(self.report.to_string());
                }
            });
    }
}

pub struct InlineError<E>(pub Option<E>);

impl<E: Display> InlineError<E> {
    pub fn show(&self, ui: &mut Ui) {
        if let Some(error) = &self.0 {
            let color = ui.visuals().error_fg_color;
            ui.label(RichText::new(error.to_string()).small().color(color));
        }
    }
}

/// A short note that an action worked, at the bottom of the window, with Undo where possible.
pub struct Toast {
    text: String,
    undoable: bool,
    shown_at: Option<f64>,
    expired: bool,
}

impl Toast {
    const SECONDS: f64 = 6.0;
    const BOTTOM_MARGIN: f32 = 24.0;

    pub fn new(text: String, undoable: bool) -> Self {
        Self {
            text,
            undoable,
            shown_at: None,
            expired: false,
        }
    }

    pub fn is_expired(&self) -> bool {
        self.expired
    }

    pub fn show(&mut self, context: &Context) -> bool {
        let now = context.input(|input| input.time);
        let shown_at = *self.shown_at.get_or_insert(now);
        let remaining = Self::SECONDS - (now - shown_at);
        if remaining <= 0.0 {
            self.expired = true;
            return false;
        }
        context.request_repaint_after(Duration::from_secs_f64(remaining));
        let undo = Area::new(Id::unique("toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -Self::BOTTOM_MARGIN))
            .order(Order::Foreground)
            .show(context, |ui| {
                Frame::popup(ui.style())
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(&self.text);
                            self.undoable && ui.button(texts().undo).clicked()
                        })
                        .inner
                    })
                    .inner
            })
            .inner;
        self.expired |= undo;
        undo
    }
}
