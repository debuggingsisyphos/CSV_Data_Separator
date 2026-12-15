use crate::messages;
use crate::review::Command;
use crate::widgets::{InlineError, entered};
use eframe::egui::{Button, Context, Id, Key, Modal, Modifiers, RichText, TextEdit, Ui};
use splitter_core::{ProposalId, ReviewSession, SplitterError};

#[derive(Clone, Copy)]
enum Decision {
    Accept,
    Ignore,
    Skip,
    SoftDecline,
    HardDecline,
}

impl Decision {
    const ALL: [Self; 5] = [
        Self::Accept,
        Self::Ignore,
        Self::Skip,
        Self::SoftDecline,
        Self::HardDecline,
    ];
    const SECONDARY: [Self; 3] = [Self::Ignore, Self::Skip, Self::SoftDecline];

    fn label(self) -> &'static str {
        match self {
            Self::Accept => messages::ACCEPT,
            Self::Ignore => messages::IGNORE,
            Self::Skip => messages::SKIP,
            Self::SoftDecline => messages::SOFT_DECLINE,
            Self::HardDecline => messages::HARD_DECLINE_ASK,
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Accept => messages::ACCEPT_HINT,
            Self::Ignore => messages::IGNORE_HINT,
            Self::Skip => messages::SKIP_HINT,
            Self::SoftDecline => messages::SOFT_DECLINE_HINT,
            Self::HardDecline => messages::HARD_DECLINE_HINT,
        }
    }

    fn key(self) -> Key {
        match self {
            Self::Accept => Key::A,
            Self::Ignore => Key::I,
            Self::Skip => Key::S,
            Self::SoftDecline => Key::D,
            Self::HardDecline => Key::X,
        }
    }

    fn button(self, ui: &Ui) -> Button<'static> {
        let visuals = ui.visuals();
        let button = match self {
            Self::Accept => Button::new(
                RichText::new(self.label())
                    .strong()
                    .color(visuals.selection.stroke.color),
            )
            .fill(visuals.selection.bg_fill),
            Self::HardDecline => Button::new(RichText::new(self.label()).weak()).frame(false),
            _ => Button::new(self.label()),
        };
        button.shortcut_text(self.key().name())
    }
}

#[derive(Default)]
pub struct DecisionBar {
    proposal: Option<ProposalId>,
    column_name: String,
    focus_column_name: bool,
    confirming_hard_decline: bool,
}

impl DecisionBar {
    const COLUMN_NAME_WIDTH: f32 = 220.0;

    pub fn column_name(&self) -> Option<&str> {
        Some(self.column_name.trim()).filter(|name| !name.is_empty())
    }

    pub fn clear(&mut self) {
        self.proposal = None;
        self.column_name.clear();
    }

    pub fn follow(&mut self, session: &ReviewSession) {
        let proposal = session.current().map(|draft| draft.proposal());
        let id = proposal.map(|proposal| proposal.id.clone());
        if id == self.proposal {
            return;
        }
        self.proposal = id;
        self.column_name = proposal
            .and_then(|proposal| proposal.candidate.suggested_name.clone())
            .unwrap_or_default();
    }

    fn accepted_name(&self, session: &ReviewSession) -> Result<String, SplitterError> {
        session.check_column_name(&self.column_name)
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming_hard_decline
    }

    pub fn show(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let problem = self
            .column_name()
            .and_then(|_| self.accepted_name(session).err());
        let chosen = ui
            .horizontal_wrapped(|ui| {
                ui.label(messages::COLUMN_NAME);
                let field = ui.add(
                    TextEdit::singleline(&mut self.column_name)
                        .hint_text(messages::COLUMN_NAME_HINT)
                        .desired_width(Self::COLUMN_NAME_WIDTH),
                );
                if std::mem::take(&mut self.focus_column_name) {
                    field.request_focus();
                }
                let named = self.column_name().is_some() && problem.is_none();
                let accepted = Self::offer(ui, Decision::Accept, named) || entered(&field, ui);
                let mut chosen = accepted.then_some(Decision::Accept);
                ui.separator();
                for decision in Decision::SECONDARY {
                    if Self::offer(ui, decision, true) {
                        chosen = Some(decision);
                    }
                }
                ui.separator();
                if Self::offer(ui, Decision::HardDecline, true) {
                    chosen = Some(Decision::HardDecline);
                }
                chosen
            })
            .inner;
        InlineError(problem).show(ui);
        chosen.and_then(|decision| self.decide(decision, session))
    }

    pub fn shortcut(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let pressed = Decision::ALL.into_iter().find(|decision| {
            ui.input_mut(|input| input.consume_key(Modifiers::NONE, decision.key()))
        });
        pressed.and_then(|decision| self.decide(decision, session))
    }

    pub fn confirmation(&mut self, context: &Context) -> Option<Command> {
        if !self.confirming_hard_decline {
            return None;
        }
        let modal = Modal::new(Id::unique("confirm_hard_decline")).show(context, |ui| {
            ui.heading(messages::CONFIRM_HARD_DECLINE);
            ui.label(messages::HARD_DECLINE_HINT);
            ui.horizontal(|ui| {
                let confirmed = ui.button(messages::HARD_DECLINE).clicked()
                    || ui.input(|input| input.key_pressed(Key::Enter));
                let cancelled = ui.button(messages::CANCEL).clicked();
                (confirmed, cancelled)
            })
            .inner
        });
        let (confirmed, cancelled) = modal.inner;
        if confirmed || cancelled || modal.should_close() {
            self.confirming_hard_decline = false;
        }
        confirmed.then_some(Command::HardDecline)
    }

    fn offer(ui: &mut Ui, decision: Decision, enabled: bool) -> bool {
        ui.add_enabled(enabled, decision.button(ui))
            .on_hover_text(decision.hint())
            .on_disabled_hover_text(messages::ACCEPT_NEEDS_NAME)
            .clicked()
    }

    fn decide(&mut self, decision: Decision, session: &ReviewSession) -> Option<Command> {
        match decision {
            Decision::Accept => {
                let name = self.accepted_name(session).ok();
                self.focus_column_name = name.is_none();
                name.map(Command::Accept)
            }
            Decision::Ignore => Some(Command::Ignore),
            Decision::Skip => Some(Command::Skip),
            Decision::SoftDecline => Some(Command::SoftDecline),
            Decision::HardDecline => {
                self.confirming_hard_decline = true;
                None
            }
        }
    }
}
