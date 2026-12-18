use crate::graphics::{Mark, ShareBar};
use crate::language::texts;
use crate::notices::InlineError;
use crate::review::Command;
use crate::widgets::{entered, shortened, value_counts, value_lines};
use eframe::egui::{Button, CollapsingHeader, Label, RichText, ScrollArea, TextEdit, Ui};
use splitter_core::{
    Proposal, ProposalId, ResidualHint, ResidualSummary, ReviewSession, RuleDraft, SessionDecline,
    SplitProgress, Step, StepId, StepKind,
};
use std::collections::BTreeSet;

pub struct TodoList {
    known: BTreeSet<ProposalId>,
    fresh: BTreeSet<ProposalId>,
    selected_step: Option<StepId>,
    progress: SplitProgress,
    residual: ResidualSummary,
    hint: Option<ResidualHint>,
    residual_name: String,
    focus_residual_name: bool,
}

impl TodoList {
    const STRONG_SHOWN: usize = 8;
    const DISPLAY_CHARS: usize = 30;
    const LEFTOVERS_SHOWN: usize = 6;
    const LEFTOVERS_ON_HOVER: usize = 20;
    const SECTION_SPACING: f32 = 12.0;

    pub fn new(session: &ReviewSession) -> Self {
        Self {
            known: Self::open_ids(session),
            fresh: BTreeSet::new(),
            selected_step: None,
            progress: session.split_progress(),
            residual: session.residual_summary(),
            hint: session.residual_hint(),
            residual_name: session.recipe().output.residual_column.clone(),
            focus_residual_name: false,
        }
    }

    pub fn refresh(&mut self, session: &ReviewSession, decided: bool) {
        self.progress = session.split_progress();
        self.residual = session.residual_summary();
        self.hint = session.residual_hint();
        if !decided {
            return;
        }
        let open = Self::open_ids(session);
        self.fresh = open.difference(&self.known).cloned().collect();
        self.known.extend(open);
        self.residual_name = session.recipe().output.residual_column.clone();
        let steps = &session.recipe().steps;
        self.selected_step
            .take_if(|selected| !steps.contains_key(selected));
    }

    pub fn shows_step(&self) -> bool {
        self.selected_step.is_some()
    }

    fn open_ids(session: &ReviewSession) -> BTreeSet<ProposalId> {
        session
            .open_proposals()
            .map(|proposal| proposal.id.clone())
            .collect()
    }

    pub fn show(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        ScrollArea::vertical()
            .show(ui, |ui| {
                self.progress_section(ui);
                ui.add_space(Self::SECTION_SPACING);
                let mut command = self.open_section(ui, session);
                ui.add_space(Self::SECTION_SPACING);
                command = command.or(self.done_section(ui, session));
                ui.add_space(Self::SECTION_SPACING);
                command.or(self.leftover_section(ui, session))
            })
            .inner
    }

    fn progress_section(&self, ui: &mut Ui) {
        let progress = self.progress;
        ui.heading(texts().progress);
        let bar = match progress.if_accepted {
            Some(if_accepted) => ShareBar::new(progress.share).with_preview(if_accepted),
            None => ShareBar::new(progress.share),
        };
        ui.add(bar).on_hover_text(texts().progress_hint);
        let mut text = format!("{} {}", texts().percent(progress.share), texts().in_columns);
        if let Some(if_accepted) = progress.if_accepted {
            text.push_str(&format!(
                ", {} {}",
                texts().percent(if_accepted),
                texts().if_accepted
            ));
        }
        ui.label(text).on_hover_text(texts().progress_hint);
    }

    fn open_section(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let open: Vec<&Proposal> = session.open_proposals().collect();
        let current = session
            .current()
            .and_then(RuleDraft::proposal)
            .map(|proposal| &proposal.id);
        ui.heading(format!("{} ({})", texts().to_do, open.len()));
        let (strong, weaker) = open.split_at(open.len().min(Self::STRONG_SHOWN));
        let mut command = strong
            .iter()
            .filter_map(|proposal| self.open_item(ui, proposal, current))
            .last();
        if !weaker.is_empty() {
            let chosen = CollapsingHeader::new(texts().weaker_suggestions.of(weaker.len()))
                .id_salt("weaker_suggestions")
                .default_open(false)
                .show(ui, |ui| {
                    weaker
                        .iter()
                        .filter_map(|proposal| self.open_item(ui, proposal, current))
                        .last()
                })
                .body_returned
                .flatten();
            command = command.or(chosen);
        }
        if let Some(hint) = &self.hint {
            let details = format!(
                "{} {}, {} \"{}\"",
                texts().percent(hint.non_empty_share),
                texts().of_rows,
                texts().for_example,
                hint.examples.join("\", \"")
            );
            let clicked = ui
                .horizontal(|ui| {
                    ui.add(Mark::Open);
                    ui.selectable_label(false, texts().name_leftover_task)
                        .on_hover_text(details)
                        .clicked()
                })
                .inner;
            self.focus_residual_name |= clicked;
        }
        if open.is_empty() && self.hint.is_none() {
            ui.weak(texts().no_more_proposals_hint);
        }
        command
    }

    fn open_item(
        &self,
        ui: &mut Ui,
        proposal: &Proposal,
        current: Option<&ProposalId>,
    ) -> Option<Command> {
        let is_current = current == Some(&proposal.id);
        let candidate = &proposal.candidate;
        ui.horizontal(|ui| {
            ui.add(if is_current {
                Mark::Current
            } else {
                Mark::Open
            });
            let text =
                RichText::new(shortened(&candidate.display, Self::DISPLAY_CHARS)).monospace();
            let clicked = ui
                .selectable_label(is_current, text)
                .on_hover_text(format!(
                    "{}: {}",
                    texts().proposal_kind(candidate.kind),
                    candidate.display
                ))
                .clicked();
            ui.weak(texts().percent(proposal.stats.coverage));
            if self.fresh.contains(&proposal.id) {
                ui.label(
                    RichText::new(texts().new)
                        .small()
                        .color(ui.visuals().selection.bg_fill),
                )
                .on_hover_text(texts().new_hint);
            }
            (clicked && !is_current).then(|| Command::Focus(proposal.id.clone()))
        })
        .inner
    }

    fn done_section(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let recipe = session.recipe();
        let declined = session.declined();
        let done = recipe.steps.len() + declined.len();
        ui.heading(format!("{} ({done})", texts().done));
        if done == 0 {
            ui.weak(texts().no_steps);
        }
        let mut command = None;
        for (id, step) in recipe.ordered_steps() {
            command = command.or(self.step_item(ui, id, step));
        }
        for decline in declined {
            Self::declined_item(ui, decline);
        }
        command
    }

    fn step_item(&mut self, ui: &mut Ui, id: &StepId, step: &Step) -> Option<Command> {
        let selected = self.selected_step.as_ref() == Some(id);
        let mark = if step.kind() == StepKind::Ignore {
            Mark::Noise
        } else {
            Mark::Done
        };
        let clicked = ui
            .horizontal(|ui| {
                ui.add(mark);
                let name = step.output_column().unwrap_or(texts().noise);
                let clicked = ui
                    .selectable_label(selected, RichText::new(name).strong())
                    .on_hover_text(texts().step_details_hint)
                    .clicked();
                ui.weak(texts().step_kind(step.kind()));
                if let Some(stats) = &step.provenance().stats {
                    ui.weak(texts().percent(stats.coverage));
                }
                clicked
            })
            .inner;
        if clicked {
            self.selected_step = (!selected).then(|| id.clone());
        }
        if !selected {
            return None;
        }
        ui.indent(id.to_string(), |ui| {
            ui.add(Label::new(RichText::new(step.rule().describe()).monospace()).wrap());
            let origin = step.provenance().origin.as_ref();
            if let Some(origin) = origin {
                ui.weak(texts().proposed_by_whom(&origin.proposer));
            }
            ui.horizontal(|ui| {
                let edit = ui
                    .button(texts().edit_step)
                    .on_hover_text(texts().edit_step_hint)
                    .clicked()
                    .then(|| Command::EditStep(id.clone()));
                let remove = ui
                    .button(texts().remove_step)
                    .on_hover_text(texts().remove_step_hint)
                    .clicked()
                    .then(|| Command::RemoveStep(id.clone()));
                edit.or(remove)
            })
            .inner
        })
        .inner
    }

    fn declined_item(ui: &mut Ui, decline: &SessionDecline) {
        ui.horizontal(|ui| {
            ui.add(Mark::Declined);
            ui.weak(shortened(&decline.display, Self::DISPLAY_CHARS));
            let how = if decline.for_good {
                texts().never
            } else {
                texts().not_now
            };
            ui.weak(how);
        });
    }

    fn leftover_section(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        ui.heading(texts().residual);
        ui.label(format!(
            "{}: {}",
            texts().leftovers,
            value_counts(&self.residual.top_tokens, Self::LEFTOVERS_SHOWN)
        ))
        .on_hover_text(value_lines(
            &self.residual.top_tokens,
            Self::LEFTOVERS_ON_HOVER,
        ));
        ui.label(texts().residual_column)
            .on_hover_text(texts().residual_column_hint);
        let current = &session.recipe().output.residual_column;
        let changed = self.residual_name.trim() != current;
        let problem = changed
            .then(|| session.check_column_name(&self.residual_name).err())
            .flatten();
        let command = ui
            .horizontal(|ui| {
                let field = ui.add(TextEdit::singleline(&mut self.residual_name));
                if std::mem::take(&mut self.focus_residual_name) {
                    field.request_focus();
                }
                let usable = changed && problem.is_none();
                let rename = ui
                    .add_enabled(usable, Button::new(texts().rename))
                    .clicked();
                (usable && (rename || entered(&field, ui)))
                    .then(|| Command::NameResidual(self.residual_name.trim().to_string()))
            })
            .inner;
        InlineError(problem).show(ui);
        command
    }
}
