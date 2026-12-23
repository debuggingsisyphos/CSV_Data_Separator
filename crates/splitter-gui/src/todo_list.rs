use crate::graphics::{Mark, ShareBar};
use crate::language::texts;
use crate::notices::InlineError;
use crate::review::Command;
use crate::widgets::{entered, shortened, value_counts, value_lines};
use eframe::egui::{Button, CollapsingHeader, Label, Response, RichText, ScrollArea, TextEdit, Ui};
use splitter_core::{
    ExtractedColumn, Proposal, ProposalId, ResidualHint, ResidualSummary, ReviewSession, RuleDraft,
    SessionDecline, SplitProgress, Step, StepId, StepKind,
};
use std::collections::BTreeSet;

pub struct TodoList {
    known: BTreeSet<ProposalId>,
    fresh: BTreeSet<ProposalId>,
    selected_step: Option<StepId>,
    progress: SplitProgress,
    residual: ResidualSummary,
    searched_residuals: Vec<(ExtractedColumn, ResidualSummary)>,
    worth_searching: BTreeSet<StepId>,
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
            searched_residuals: session.searched_residuals(),
            worth_searching: Self::worth_searching(session),
            hint: session.residual_hint(),
            residual_name: session.recipe().output.residual_column.clone(),
            focus_residual_name: false,
        }
    }

    pub fn refresh(&mut self, session: &ReviewSession, decided: bool) {
        self.progress = session.split_progress();
        self.residual = session.residual_summary();
        self.searched_residuals = session.searched_residuals();
        self.hint = session.residual_hint();
        if !decided {
            return;
        }
        let open = Self::open_ids(session);
        self.fresh = open.difference(&self.known).cloned().collect();
        self.known.extend(open);
        self.worth_searching = Self::worth_searching(session);
        self.residual_name = session.recipe().output.residual_column.clone();
        let steps = &session.recipe().steps;
        self.selected_step
            .take_if(|selected| !steps.contains_key(selected));
    }

    pub fn shows_step(&self) -> bool {
        self.selected_step.is_some()
    }

    fn worth_searching(session: &ReviewSession) -> BTreeSet<StepId> {
        let steps = session.recipe().steps.keys();
        steps
            .filter(|id| session.is_worth_searching(id))
            .cloned()
            .collect()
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
        let readable = session.recipe().readable_columns();
        let by_source: Vec<(&str, Vec<&Proposal>)> = readable
            .into_iter()
            .map(|column| {
                let of_column = open.iter().filter(|proposal| proposal.source == column);
                (column, of_column.copied().collect())
            })
            .filter(|(_, proposals): &(_, Vec<_>)| !proposals.is_empty())
            .collect();
        let input = &session.recipe().input.column;
        let several_sources = by_source.iter().any(|(column, _)| column != input);
        let mut command = None;
        for (column, proposals) in &by_source {
            if several_sources {
                let count = texts().number(proposals.len());
                ui.strong(texts().links.suggestions_in.fill(&[column, &count]));
            }
            command = command.or(self.open_items(ui, column, proposals, current));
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

    /// The suggestions for one column, the strongest shown and the others folded away.
    fn open_items(
        &self,
        ui: &mut Ui,
        column: &str,
        proposals: &[&Proposal],
        current: Option<&ProposalId>,
    ) -> Option<Command> {
        let (strong, weaker) = proposals.split_at(proposals.len().min(Self::STRONG_SHOWN));
        let command = strong
            .iter()
            .filter_map(|proposal| self.open_item(ui, proposal, current))
            .last();
        if weaker.is_empty() {
            return command;
        }
        let chosen = CollapsingHeader::new(texts().weaker_suggestions.of(weaker.len()))
            .id_salt(("weaker_suggestions", column))
            .default_open(false)
            .show(ui, |ui| {
                weaker
                    .iter()
                    .filter_map(|proposal| self.open_item(ui, proposal, current))
                    .last()
            })
            .body_returned
            .flatten();
        command.or(chosen)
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
            command = command.or(self.step_item(ui, session, id, step));
        }
        for decline in declined {
            Self::declined_item(ui, decline);
        }
        command
    }

    fn step_item(
        &mut self,
        ui: &mut Ui,
        session: &ReviewSession,
        id: &StepId,
        step: &Step,
    ) -> Option<Command> {
        let selected = self.selected_step.as_ref() == Some(id);
        let mark = if step.kind() == StepKind::Ignore {
            Mark::Noise
        } else {
            Mark::Done
        };
        let (clicked, searches) = ui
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
                if !session.recipe().reads_input(step) {
                    ui.weak(texts().links.extracted_from.fill(&[&step.source()]));
                }
                let searches = self.worth_searching.contains(id)
                    && ui
                        .small_button(texts().links.search_within)
                        .on_hover_text(texts().links.search_within_hint)
                        .clicked();
                (clicked, searches)
            })
            .inner;
        if clicked {
            self.selected_step = (!selected).then(|| id.clone());
        }
        if searches {
            return Some(Command::SearchIn(id.clone()));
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
            ui.horizontal_wrapped(|ui| {
                let edit = ui
                    .button(texts().edit_step)
                    .on_hover_text(texts().edit_step_hint)
                    .clicked()
                    .then(|| Command::EditStep(id.clone()));
                let search = Self::search_button(ui, session, id, step);
                edit.or(search)
                    .or(Self::remove_button(ui, session, id, step))
            })
            .inner
        })
        .inner
    }

    /// Starts or ends the search for rules in the column a step extracts.
    fn search_button(
        ui: &mut Ui,
        session: &ReviewSession,
        id: &StepId,
        step: &Step,
    ) -> Option<Command> {
        step.extracted_column()?;
        let says = &texts().links;
        let (label, hint, command) = if session.searches_in(id) {
            let stop = Command::StopSearchingIn(id.clone());
            (says.stop_searching, says.stop_searching_hint, stop)
        } else {
            let search = Command::SearchIn(id.clone());
            (says.search_within, says.search_within_hint, search)
        };
        let clicked = ui.button(label).on_hover_text(hint).clicked();
        clicked.then_some(command)
    }

    /// Removes a step. One that others read is removed with them, and only after a second click
    /// on a button that names what goes.
    fn remove_button(
        ui: &mut Ui,
        session: &ReviewSession,
        id: &StepId,
        step: &Step,
    ) -> Option<Command> {
        let readers = session.recipe().readers_of(id).len();
        let removes = if readers == 0 {
            ui.button(texts().remove_step)
                .on_hover_text(texts().remove_step_hint)
                .clicked()
        } else {
            let says = &texts().links;
            let column = step.output_column().unwrap_or_default();
            let read = session.columns_read_from(id).join(", ");
            let confirmed = ui.menu_button(texts().remove_step, |ui| {
                ui.label(says.remove_with_readers_hint.fill(&[&read]));
                ui.button(
                    says.remove_with_readers
                        .fill(&[&column, &says.rules.of(readers)]),
                )
                .clicked()
            });
            confirmed.inner.unwrap_or(false)
        };
        removes.then(|| Command::RemoveStep(id.clone()))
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

    fn leftovers(ui: &mut Ui, label: &str, residual: &ResidualSummary) -> Response {
        let shown = value_counts(&residual.top_tokens, Self::LEFTOVERS_SHOWN);
        ui.label(format!("{label}: {shown}"))
            .on_hover_text(value_lines(&residual.top_tokens, Self::LEFTOVERS_ON_HOVER))
    }

    fn leftover_section(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        ui.heading(texts().residual);
        Self::leftovers(ui, texts().leftovers, &self.residual);
        for (column, residual) in &self.searched_residuals {
            let label = texts().links.left_in.fill(&[&column.name]);
            Self::leftovers(ui, &label, residual).on_hover_text(texts().links.left_in_hint);
        }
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
