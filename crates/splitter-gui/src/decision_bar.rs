use crate::language::texts;
use crate::notices::InlineError;
use crate::review::Command;
use crate::widgets::{entered, key_hint, primary_button};
use eframe::egui::{Button, ComboBox, Context, Id, Key, Modal, Modifiers, RichText, TextEdit, Ui};
use splitter_core::{
    DraftOrigin, ProposalId, ReviewSession, RuleDraft, SplitterError, StepId, StepKind,
};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Decision {
    #[default]
    Accept,
    Ignore,
    Skip,
    SoftDecline,
    HardDecline,
    Close,
}

impl Decision {
    const ALL: [Self; 6] = [
        Self::Accept,
        Self::Ignore,
        Self::Skip,
        Self::SoftDecline,
        Self::HardDecline,
        Self::Close,
    ];
    const SECONDARY: [Self; 4] = [Self::Ignore, Self::Skip, Self::SoftDecline, Self::Close];

    /// Whether the decision can be taken on the rule: only proposals are skipped or
    /// declined, and only other rules are closed.
    fn applies_to(self, session: &ReviewSession, draft: &RuleDraft) -> bool {
        let is_proposal = draft.proposal().is_some();
        let is_read = draft
            .edited_step()
            .is_some_and(|id| !session.recipe().readers_of(id).is_empty());
        match self {
            Self::Accept => true,
            Self::Ignore => draft.kind() != StepKind::Ignore && !is_read,
            Self::Skip | Self::SoftDecline | Self::HardDecline => is_proposal,
            Self::Close => !is_proposal,
        }
    }

    fn label(self, kind: StepKind) -> &'static str {
        match (self, kind) {
            (Self::Accept, StepKind::ExtractValue) => texts().accept,
            (Self::Accept, StepKind::ExtractFlag) => texts().accept_flag,
            (Self::Accept, StepKind::Ignore) => texts().remove_noise,
            (Self::Ignore, _) => texts().ignore,
            (Self::Skip, _) => texts().skip,
            (Self::SoftDecline, _) => texts().soft_decline,
            (Self::HardDecline, _) => texts().hard_decline_ask,
            (Self::Close, _) => texts().close_rule,
        }
    }

    fn hint(self, kind: StepKind) -> &'static str {
        match (self, kind) {
            (Self::Accept, StepKind::ExtractValue) => texts().accept_hint,
            (Self::Accept, StepKind::ExtractFlag) => texts().accept_flag_hint,
            (Self::Accept, StepKind::Ignore) => texts().remove_noise_hint,
            (Self::Ignore, _) => texts().ignore_hint,
            (Self::Skip, _) => texts().skip_hint,
            (Self::SoftDecline, _) => texts().soft_decline_hint,
            (Self::HardDecline, _) => texts().hard_decline_hint,
            (Self::Close, _) => texts().close_rule_hint,
        }
    }

    fn key(self) -> Key {
        match self {
            Self::Accept => Key::A,
            Self::Ignore => Key::I,
            Self::Skip => Key::S,
            Self::SoftDecline => Key::D,
            Self::HardDecline => Key::X,
            Self::Close => Key::Escape,
        }
    }

    fn button(self, ui: &Ui, kind: StepKind, suggested: Self) -> Button<'static> {
        let label = self.label(kind);
        let button = match self {
            _ if self == suggested => primary_button(ui, label),
            Self::HardDecline => Button::new(RichText::new(label).weak()).frame(false),
            _ => Button::new(label),
        };
        button.shortcut_text(key_hint(ui, self.key().name(), self == suggested))
    }
}

/// Which rule is open, so that its name is filled in once when it opens.
#[derive(Clone, PartialEq, Eq)]
enum OpenRule {
    Proposal(ProposalId),
    Own,
    Step(StepId),
}

impl OpenRule {
    fn of(draft: &RuleDraft) -> Self {
        match draft.origin() {
            DraftOrigin::Proposal(queued) => Self::Proposal(queued.proposal().id.clone()),
            DraftOrigin::Manual => Self::Own,
            DraftOrigin::AcceptedStep(id) => Self::Step(id.clone()),
        }
    }
}

#[derive(Default)]
pub struct DecisionBar {
    open: Option<OpenRule>,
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
        self.open = None;
        self.column_name.clear();
    }

    pub fn follow(&mut self, session: &ReviewSession) {
        let draft = session.current();
        let open = draft.map(OpenRule::of);
        if open == self.open {
            return;
        }
        self.open = open;
        self.suggested = if session.suggests_ignoring() {
            Decision::Ignore
        } else {
            Decision::Accept
        };
        self.column_name = draft
            .and_then(RuleDraft::suggested_name)
            .unwrap_or_default()
            .to_string();
    }

    fn accepted_name(&self, session: &ReviewSession) -> Result<String, SplitterError> {
        session.check_column_name(&self.column_name)
    }

    pub fn is_confirming(&self) -> bool {
        self.confirming_hard_decline
    }

    pub fn show(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let draft = session.current()?;
        let kind = draft.kind();
        let names_column = kind.produces_column();
        let problem = self
            .column_name()
            .filter(|_| names_column)
            .and_then(|_| self.accepted_name(session).err());
        let mut command = Self::type_row(ui, session, draft);
        let chosen = ui
            .horizontal_wrapped(|ui| {
                let mut chosen = None;
                let offered = |decision: Decision| decision.applies_to(session, draft);
                if self.suggested == Decision::Ignore && offered(Decision::Ignore) {
                    if self.offer(ui, Decision::Ignore, kind) {
                        chosen = Some(Decision::Ignore);
                    }
                    ui.separator();
                }
                let mut entered_name = false;
                if names_column {
                    ui.label(texts().column_name);
                    let field = ui.add(
                        TextEdit::singleline(&mut self.column_name)
                            .hint_text(texts().column_name_hint)
                            .desired_width(Self::COLUMN_NAME_WIDTH),
                    );
                    if std::mem::take(&mut self.focus_column_name) {
                        field.request_focus();
                    }
                    entered_name = entered(&field, ui);
                }
                let named = !names_column || (self.column_name().is_some() && problem.is_none());
                let ready = named && !draft.is_blank();
                let waiting_for = if draft.is_blank() {
                    texts().enter_regex
                } else {
                    texts().accept_needs_name
                };
                let accept = Decision::Accept.button(ui, kind, self.suggested);
                let accepted = ui
                    .add_enabled(ready, accept)
                    .on_hover_text(Decision::Accept.hint(kind))
                    .on_disabled_hover_text(waiting_for)
                    .clicked();
                if accepted || entered_name {
                    chosen = Some(Decision::Accept);
                }
                ui.separator();
                let secondary = Decision::SECONDARY
                    .into_iter()
                    .filter(|decision| offered(*decision) && *decision != self.suggested);
                for decision in secondary {
                    if self.offer(ui, decision, kind) {
                        chosen = Some(decision);
                    }
                }
                if offered(Decision::HardDecline) {
                    ui.separator();
                    if self.offer(ui, Decision::HardDecline, kind) {
                        chosen = Some(Decision::HardDecline);
                    }
                }
                chosen
            })
            .inner;
        InlineError(problem).show(ui);
        command = command.or(chosen.and_then(|decision| self.decide(decision, session)));
        command
    }

    /// The type of the open rule; switching it keeps what was set for the other types.
    fn type_row(ui: &mut Ui, session: &ReviewSession, draft: &RuleDraft) -> Option<Command> {
        let current = draft.kind();
        let readers = draft
            .edited_step()
            .map(|id| session.columns_read_from(id).join(", "))
            .filter(|readers| !readers.is_empty());
        ui.horizontal_wrapped(|ui| {
            ui.label(texts().step_kind)
                .on_hover_text(texts().rule_type_hint);
            let chosen = StepKind::ALL
                .into_iter()
                .filter(|&kind| {
                    let label = RichText::new(texts().step_kind(kind)).strong();
                    let possible = kind == current || readers.is_none();
                    let button = ui
                        .add_enabled(possible, Button::selectable(kind == current, label))
                        .on_hover_text(texts().rule_type_hint);
                    let clicked = button.clicked();
                    if let Some(readers) = &readers {
                        button
                            .on_disabled_hover_text(texts().links.read_by_others.fill(&[readers]));
                    }
                    clicked && kind != current
                })
                .last()
                .map(Command::SetKind);
            chosen.or(Self::source_choice(ui, session, draft))
        })
        .inner
    }

    /// The column the rule reads, offered once there is more than the whole cell to read.
    fn source_choice(ui: &mut Ui, session: &ReviewSession, draft: &RuleDraft) -> Option<Command> {
        let columns = session.readable_columns();
        if columns.len() == 1 {
            return None;
        }
        let says = &texts().links;
        let input = &session.recipe().input.column;
        let label = |column: &str| {
            if column == input {
                says.whole_cell.fill(&[&column])
            } else {
                column.to_string()
            }
        };
        let current = draft.step().source();
        ui.separator();
        ui.label(says.reads_from)
            .on_hover_text(says.reads_from_hint);
        ComboBox::from_id_salt("reads_from")
            .selected_text(label(current))
            .show_ui(ui, |ui| {
                columns
                    .iter()
                    .filter(|column| {
                        ui.selectable_label(*column == current, label(column))
                            .clicked()
                            && *column != current
                    })
                    .last()
                    .map(|column| Command::ReadFrom(column.clone()))
            })
            .inner
            .flatten()
    }

    pub fn shortcut(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let draft = session.current()?;
        let pressed = Decision::ALL.into_iter().find(|decision| {
            decision.applies_to(session, draft)
                && ui.input_mut(|input| input.consume_key(Modifiers::NONE, decision.key()))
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

    fn offer(&self, ui: &mut Ui, decision: Decision, kind: StepKind) -> bool {
        ui.add(decision.button(ui, kind, self.suggested))
            .on_hover_text(decision.hint(kind))
            .clicked()
    }

    fn decide(&mut self, decision: Decision, session: &ReviewSession) -> Option<Command> {
        let names_column = session
            .current()
            .is_some_and(|draft| draft.kind().produces_column());
        match decision {
            Decision::Accept if !names_column => Some(Command::Ignore),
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
            Decision::Close => Some(Command::CloseRule),
        }
    }
}
