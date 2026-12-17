use crate::language::texts;
use crate::notices::InlineError;
use crate::review::Command;
use crate::widgets::{entered, primary_button};
use eframe::egui::{Button, Context, Id, Key, Modal, Modifiers, RichText, TextEdit, Ui};
use splitter_core::{ProposalId, ReviewSession, SplitterError};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Decision {
    #[default]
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
            Self::Accept => texts().accept,
            Self::Ignore => texts().ignore,
            Self::Skip => texts().skip,
            Self::SoftDecline => texts().soft_decline,
            Self::HardDecline => texts().hard_decline_ask,
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Accept => texts().accept_hint,
            Self::Ignore => texts().ignore_hint,
            Self::Skip => texts().skip_hint,
            Self::SoftDecline => texts().soft_decline_hint,
            Self::HardDecline => texts().hard_decline_hint,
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

    fn button(self, ui: &Ui, suggested: Self) -> Button<'static> {
        let button = match self {
            _ if self == suggested => primary_button(ui, self.label()),
            Self::HardDecline => Button::new(RichText::new(self.label()).weak()).frame(false),
            _ => Button::new(self.label()),
        };
        button.shortcut_text(self.key().name())
    }
}

#[derive(Default)]
pub struct DecisionBar {
    proposal: Option<ProposalId>,
    suggested: Decision,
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
        self.suggested = if session.suggests_ignoring() {
            Decision::Ignore
        } else {
            Decision::Accept
        };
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
                let mut chosen = None;
                if self.suggested == Decision::Ignore {
                    if self.offer(ui, Decision::Ignore, true) {
                        chosen = Some(Decision::Ignore);
                    }
                    ui.separator();
                }
                ui.label(texts().column_name);
                let field = ui.add(
                    TextEdit::singleline(&mut self.column_name)
                        .hint_text(texts().column_name_hint)
                        .desired_width(Self::COLUMN_NAME_WIDTH),
                );
                if std::mem::take(&mut self.focus_column_name) {
                    field.request_focus();
                }
                let named = self.column_name().is_some() && problem.is_none();
                if self.offer(ui, Decision::Accept, named) || entered(&field, ui) {
                    chosen = Some(Decision::Accept);
                }
                ui.separator();
                let secondary = Decision::SECONDARY
                    .into_iter()
                    .filter(|decision| *decision != self.suggested);
                for decision in secondary {
                    if self.offer(ui, decision, true) {
                        chosen = Some(decision);
                    }
                }
                ui.separator();
                if self.offer(ui, Decision::HardDecline, true) {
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
            ui.heading(texts().confirm_hard_decline);
            ui.label(texts().hard_decline_hint);
            ui.horizontal(|ui| {
                let confirmed = ui.button(texts().hard_decline).clicked()
                    || ui.input(|input| input.key_pressed(Key::Enter));
                let cancelled = ui.button(texts().cancel).clicked();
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

    fn offer(&self, ui: &mut Ui, decision: Decision, enabled: bool) -> bool {
        ui.add_enabled(enabled, decision.button(ui, self.suggested))
            .on_hover_text(decision.hint())
            .on_disabled_hover_text(texts().accept_needs_name)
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
