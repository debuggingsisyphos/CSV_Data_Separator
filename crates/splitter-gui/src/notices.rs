use crate::language::{self, texts};
use eframe::egui::{
    Align, Align2, Area, CollapsingHeader, Context, Frame, Id, Layout, Order, RichText, Stroke, Ui,
    Vec2,
};
use splitter_core::ProblemReport;
use std::fmt::Display;
use std::time::Duration;

enum Notice {
    Info(String),
    Problem(ProblemReport),
    /// An error the core does not know, in the words it came with.
    Error(String),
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

    pub fn clear(&mut self) {
        self.notice = None;
    }

    pub fn report<T, E: Into<anyhow::Error>>(&mut self, result: Result<T, E>) -> Option<T> {
        result.map_err(|error| self.error(error)).ok()
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let dismissed = match &self.notice {
            None => false,
            Some(Notice::Info(text)) => Self::info_line(ui, text),
            Some(Notice::Problem(report)) => ProblemCard(report).show(ui),
            Some(Notice::Error(text)) => ErrorCard::show(ui, |ui| {
                ui.label(RichText::new(text).color(ui.visuals().error_fg_color));
            }),
        };
        if dismissed {
            self.clear();
        }
    }

    fn info_line(ui: &mut Ui, text: &str) -> bool {
        ui.horizontal_wrapped(|ui| {
            let dismissed = ui.small_button(language::DISMISS).clicked();
            ui.label(RichText::new(text).strong());
            dismissed
        })
        .inner
    }
}

/// The frame every error is shown in, with its dismiss button.
struct ErrorCard;

impl ErrorCard {
    const STROKE_WIDTH: f32 = 1.0;
    const MARGIN: i8 = 8;
    const CORNER_RADIUS: u8 = 4;
    const SPACE_BELOW: f32 = 6.0;

    /// Returns true when the card is dismissed.
    fn show(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) -> bool {
        let color = ui.visuals().error_fg_color;
        let dismissed = Frame::new()
            .stroke(Stroke::new(Self::STROKE_WIDTH, color))
            .corner_radius(Self::CORNER_RADIUS)
            .inner_margin(Self::MARGIN)
            .show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let dismissed = ui.small_button(language::DISMISS).clicked();
                    ui.with_layout(Layout::top_down(Align::Min), contents);
                    dismissed
                })
                .inner
            })
            .inner;
        ui.add_space(Self::SPACE_BELOW);
        dismissed
    }
}

/// A problem of the core: what happened and where, what to do, and the details folded away.
struct ProblemCard<'a>(&'a ProblemReport);

impl ProblemCard<'_> {
    fn show(&self, ui: &mut Ui) -> bool {
        ErrorCard::show(ui, |ui| {
            let words = &texts().problems;
            let problem = &self.0.problem;
            let color = ui.visuals().error_fg_color;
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
            if !problem.fixes.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(words.what_to_do);
                    ui.label(words.plan(&problem.fixes));
                });
            }
            self.details(ui);
        })
    }

    fn details(&self, ui: &mut Ui) {
        let words = &texts().problems;
        CollapsingHeader::new(words.details)
            .id_salt("problem_details")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.weak(words.error_code);
                    ui.monospace(self.0.problem.kind.name());
                });
                for circumstance in &self.0.circumstances {
                    ui.weak(circumstance);
                }
                if ui
                    .button(words.copy_details)
                    .on_hover_text(words.copy_details_hint)
                    .clicked()
                {
                    ui.ctx().copy_text(self.0.to_string());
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
