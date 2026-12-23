use crate::csv_source::{ColumnSample, CsvSource};
use crate::decision_log::{Decision, DecisionDetails, DecisionLog};
use crate::draft::{
    CorrectionEntry, PatternEdit, ProposalQueue, QueuedProposal, RuleDraft, VocabularyEntry,
};
use crate::error::{Result, SplitterError};
use crate::identity::{ContentHash, ProposalId, StepId};
use crate::project::{ProjectConfig, ProposalSettings};
use crate::proposal::{AnalyzedSample, PatternStats, Proposal, ProposalEngine};
use crate::recipe::Recipe;
use crate::rule::RuleDefinition;
use crate::step::{OnMultiple, Step, StepKind, ValueRange};
use crate::suggestion::{PreparedProposals, PreparedStep};
use crate::text::Tokenizer;
use crate::whole_column::WholeColumn;
use crate::working_sample::{
    AppliedRecipe, Preview, PreviewRows, ResidualHint, ResidualSummary, WorkingSample,
};
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub struct SessionInput {
    pub file_name: String,
    pub sha256: ContentHash,
    pub rows: usize,
    pub headers: Vec<String>,
}

impl SessionInput {
    pub fn describe(source: &CsvSource, rows: usize) -> Self {
        Self {
            file_name: source.file_name().to_string(),
            sha256: source.fingerprint().clone(),
            rows,
            headers: source.headers().to_vec(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionDecline {
    pub id: ProposalId,
    pub display: String,
    pub for_good: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitProgress {
    pub share: f64,
    pub if_accepted: Option<f64>,
}

#[derive(Debug, Clone)]
struct SessionState {
    recipe: Recipe,
    declined: Vec<SessionDecline>,
    skipped: Vec<ProposalId>,
}

impl SessionState {
    fn excludes(&self, id: &ProposalId) -> bool {
        self.recipe.is_declined(id) || self.declined.iter().any(|declined| declined.id == *id)
    }

    fn remember_decline(&mut self, proposal: &Proposal, for_good: bool) {
        self.declined.push(SessionDecline {
            id: proposal.id.clone(),
            display: proposal.candidate.display.clone(),
            for_good,
        });
    }

    fn skip(&mut self, id: &ProposalId) {
        self.skipped.retain(|skipped| skipped != id);
        self.skipped.push(id.clone());
    }
}

/// Everything a decision changes, so that a decision that fails leaves the session as it was.
struct Checkpoint {
    state: SessionState,
    history: Vec<SessionState>,
    applied: AppliedRecipe,
    queue: ProposalQueue,
    draft: Option<RuleDraft>,
    decisions: usize,
}

impl Checkpoint {
    fn of(session: &ReviewSession) -> Self {
        Self {
            state: session.state.clone(),
            history: session.history.clone(),
            applied: session.sample.applied(),
            queue: session.queue.clone(),
            draft: session.draft.clone(),
            decisions: session.decisions,
        }
    }

    fn restore(self, session: &mut ReviewSession) {
        session.state = self.state;
        session.history = self.history;
        session.sample.restore(self.applied);
        session.queue = self.queue;
        session.draft = self.draft;
        session.decisions = self.decisions;
    }
}

pub struct ReviewSession {
    input: SessionInput,
    settings: ProposalSettings,
    sample: WorkingSample,
    state: SessionState,
    history: Vec<SessionState>,
    queue: ProposalQueue,
    draft: Option<RuleDraft>,
    log: DecisionLog,
    decisions: usize,
    prepared: Vec<(ProposalId, PreparedStep)>,
    whole_column: Arc<[String]>,
}

impl ReviewSession {
    /// Starts the review of a column's values; changes chosen in the column check come first.
    pub fn start(
        sample: &ColumnSample,
        input: SessionInput,
        recipe: Recipe,
        config: &ProjectConfig,
        base_dir: &Path,
        mut log: DecisionLog,
        prepared: &[PreparedStep],
    ) -> Result<Self> {
        recipe.validate_against(&input.headers)?;
        if sample.column() != recipe.input.column {
            return Err(SplitterError::InvalidRecipe(format!(
                "the sample comes from column '{}', but the recipe reads column '{}'",
                sample.column(),
                recipe.input.column
            )));
        }
        let mut engine =
            ProposalEngine::standard(config.proposals.clone(), &recipe.input.column, base_dir);
        engine.prepare(PreparedProposals::of(prepared));
        let whole_column = Arc::clone(sample.whole_column());
        let sample = sample.read_with(&recipe.input);
        let analyzed = AnalyzedSample::analyze(&sample, &Tokenizer::default());
        let working = WorkingSample::new(analyzed, engine, &recipe)?;
        log.session_started(&input, &recipe.input.column)?;
        let mut session = Self {
            input,
            settings: config.proposals.clone(),
            sample: working,
            state: SessionState {
                recipe,
                declined: Vec::new(),
                skipped: Vec::new(),
            },
            history: Vec::new(),
            queue: ProposalQueue::default(),
            draft: None,
            log,
            decisions: 0,
            whole_column,
            prepared: prepared
                .iter()
                .filter_map(|step| Some((step.candidate()?.id(), step.clone())))
                .collect(),
        };
        session.refresh()?;
        Ok(session)
    }

    pub fn recipe(&self) -> &Recipe {
        &self.state.recipe
    }

    pub fn input(&self) -> &SessionInput {
        &self.input
    }

    pub fn settings(&self) -> &ProposalSettings {
        &self.settings
    }

    pub fn sample(&self) -> &WorkingSample {
        &self.sample
    }

    pub fn log(&self) -> &DecisionLog {
        &self.log
    }

    /// The column-check change a proposal comes from, if it does.
    pub fn prepared_step(&self, id: &ProposalId) -> Option<&PreparedStep> {
        self.prepared
            .iter()
            .find(|(prepared, _)| prepared == id)
            .map(|(_, step)| step)
    }

    /// Whether the open proposal comes from a column check that chose to remove its text, so
    /// that Ignore is the decision offered first.
    pub fn suggests_ignoring(&self) -> bool {
        self.current()
            .and_then(RuleDraft::proposal)
            .and_then(|proposal| self.prepared_step(&proposal.id))
            .is_some_and(PreparedStep::ignores)
    }

    pub fn current(&self) -> Option<&RuleDraft> {
        self.draft.as_ref()
    }

    pub fn open_proposals(&self) -> impl Iterator<Item = &Proposal> {
        self.queue.proposals()
    }

    pub fn declined(&self) -> &[SessionDecline] {
        &self.state.declined
    }

    /// Opens a new rule of the person's own, with no pattern yet.
    pub fn start_manual_rule(&mut self, kind: StepKind) -> Result<()> {
        let source = &self.state.recipe.input.column;
        let draft = RuleDraft::manual(kind, source, &self.settings.missing_value);
        self.open_draft(draft)
    }

    /// Opens an accepted step to change it; the sample shows the recipe without it meanwhile.
    pub fn edit_step(&mut self, id: &StepId) -> Result<()> {
        let step = self
            .state
            .recipe
            .steps
            .get(id)
            .ok_or_else(|| SplitterError::decision(format!("the recipe has no step '{id}'")))?
            .clone();
        self.open_draft(RuleDraft::of_step(id.clone(), step))
    }

    /// Closes an own or changed rule without accepting it and returns to the proposals.
    pub fn close_rule(&mut self) -> Result<()> {
        self.show_front()
    }

    pub fn set_kind(&mut self, kind: StepKind) -> Result<()> {
        let missing_value = self.settings.missing_value.clone();
        self.edit_draft(|draft, sample| draft.set_kind(sample, kind, &missing_value))
    }

    pub fn focus(&mut self, id: &ProposalId) -> Result<()> {
        if !self.queue.bring_to_front(id) {
            return Err(SplitterError::decision("the proposal is no longer open"));
        }
        self.show_front()
    }

    pub fn queue_len(&self) -> usize {
        self.queue.len()
    }

    pub fn decisions(&self) -> usize {
        self.decisions
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn alternatives(&self) -> &[Proposal] {
        self.draft
            .as_ref()
            .and_then(RuleDraft::proposal)
            .map_or(&[], |proposal| proposal.alternatives.as_slice())
    }

    pub fn next_alternative(&mut self) -> Result<()> {
        if !self.queue.switch_to_next_alternative() {
            return Err(SplitterError::decision("this proposal has no alternatives"));
        }
        self.show_front()
    }

    pub fn discard_edits(&mut self) -> Result<()> {
        self.edit_draft(|draft, sample| draft.discard_edits(sample))
    }

    pub fn evaluate_pattern(&self, kind: StepKind, pattern: &str) -> Result<PatternStats> {
        let step = self.manual_step(kind, "", pattern);
        Ok(self.sample.measure(&step)?.0)
    }

    /// What the open rule would be with this regex, without changing it.
    pub fn try_pattern(&self, pattern: &str) -> Result<PatternEdit> {
        self.require_draft()?.try_pattern(&self.sample, pattern)
    }

    pub fn edit_pattern(&mut self, pattern: &str) -> Result<()> {
        self.edit_draft(|draft, sample| draft.edit_pattern(sample, pattern))
    }

    pub fn set_unless(&mut self, unless: Option<&str>) -> Result<()> {
        self.edit_draft(|draft, sample| draft.set_unless(sample, unless))
    }

    pub fn set_range(&mut self, range: Option<ValueRange>) -> Result<()> {
        self.edit_draft(|draft, sample| draft.set_range(sample, range))
    }

    pub fn suggested_range(&self) -> Result<Option<ValueRange>> {
        self.require_draft()?.suggested_range(&self.sample)
    }

    pub fn set_on_multiple(&mut self, mode: OnMultiple) -> Result<()> {
        self.edit_draft(|draft, sample| draft.set_on_multiple(sample, mode))
    }

    pub fn set_missing_value(&mut self, value: &str) -> Result<()> {
        self.edit_draft(|draft, sample| draft.set_missing_value(sample, value))
    }

    pub fn vocabulary(&self) -> Result<Vec<VocabularyEntry>> {
        self.require_draft()?.vocabulary(&self.sample)
    }

    pub fn corrections(&self) -> Result<Vec<CorrectionEntry>> {
        self.require_draft()?.corrections(&self.sample)
    }

    /// Lets the listed misspellings be corrected; the others are kept out as no typos.
    pub fn keep_corrections(&mut self, keep: &[String]) -> Result<()> {
        self.edit_draft(|draft, sample| draft.keep_corrections(sample, keep))
    }

    pub fn keep_values(&mut self, keep: &[String]) -> Result<()> {
        self.edit_draft(|draft, sample| draft.keep_values(sample, keep))
    }

    /// Writes the open rule into the recipe as the step of its type; a changed step keeps its
    /// place.
    pub fn accept(&mut self, name: &str) -> Result<StepId> {
        let draft = self.require_draft()?.clone();
        let column_name = draft
            .kind()
            .produces_column()
            .then(|| self.check_column_name(name))
            .transpose()?;
        let finished_name = column_name.as_deref().unwrap_or_default();
        let step = draft.finished_step(&self.sample, finished_name, self.log.user())?;
        let details = DecisionDetails {
            edited_pattern: draft.edited_pattern(),
            step_id: None,
            column_name,
        };
        self.decide(|session| {
            session.remember();
            let recipe = &mut session.state.recipe;
            let step_id = match draft.edited_step() {
                Some(id) => {
                    recipe.replace_step(id, step)?;
                    id.clone()
                }
                None => recipe.add_step(step),
            };
            let details = DecisionDetails {
                step_id: Some(step_id.clone()),
                ..details
            };
            session.conclude(draft.acceptance(), draft.queued(), details)?;
            Ok(step_id)
        })
    }

    /// Accepts the open rule as noise: its text is removed and no column is written.
    pub fn ignore(&mut self) -> Result<StepId> {
        self.decide(|session| {
            session.set_kind(StepKind::Ignore)?;
            session.accept("")
        })
    }

    pub fn hard_decline(&mut self) -> Result<()> {
        let user = self.log.user().to_string();
        self.decide_on_proposal(Decision::HardDecline, |state, proposal| {
            state
                .recipe
                .decline(proposal.id.clone(), proposal.declined_by(&user));
            state.remember_decline(proposal, true);
        })
    }

    pub fn soft_decline(&mut self) -> Result<()> {
        self.decide_on_proposal(Decision::SoftDecline, |state, proposal| {
            state.remember_decline(proposal, false);
        })
    }

    pub fn skip(&mut self) -> Result<()> {
        self.decide_on_proposal(Decision::Skip, |state, proposal| state.skip(&proposal.id))
    }

    /// Writes a rule of the person's own in one go, as opening, editing and accepting it does.
    pub fn add_manual(&mut self, kind: StepKind, name: &str, pattern: &str) -> Result<StepId> {
        self.decide(|session| {
            session.start_manual_rule(kind)?;
            session.edit_pattern(pattern)?;
            session.accept(name)
        })
    }

    pub fn name_residual(&mut self, name: &str) -> Result<()> {
        let name = self.check_column_name(name)?;
        self.decide(|session| {
            session.remember();
            session.state.recipe.output.residual_column = name.clone();
            let details = DecisionDetails {
                column_name: Some(name),
                ..DecisionDetails::default()
            };
            session.conclude(Decision::NameResidual, None, details)
        })
    }

    pub fn remove_step(&mut self, id: &StepId) -> Result<()> {
        self.decide(|session| {
            session.remember();
            session.state.recipe.remove_step(id)?;
            let details = DecisionDetails {
                step_id: Some(id.clone()),
                ..DecisionDetails::default()
            };
            session.conclude(Decision::RemoveStep, None, details)
        })
    }

    pub fn undo(&mut self) -> Result<()> {
        self.decide(|session| {
            let previous = session
                .history
                .pop()
                .ok_or_else(|| SplitterError::decision("there is nothing to undo"))?;
            session.state = previous;
            session.conclude(Decision::Undo, None, DecisionDetails::default())
        })
    }

    pub fn preview(&self, rows: usize, selection: PreviewRows) -> Result<Preview> {
        let proposed = self.measurable_rule();
        self.sample.preview(proposed, rows, selection)
    }

    /// Every row of the column, split with the recipe so far and the open rule.
    pub fn whole_column(&self) -> Result<WholeColumn> {
        self.sample.whole_column(
            Arc::clone(&self.whole_column),
            self.state.recipe.input.clone(),
            self.measurable_rule(),
        )
    }

    pub fn split_progress(&self) -> SplitProgress {
        if self.state.recipe.has_named_residual() {
            return SplitProgress {
                share: 1.0,
                if_accepted: None,
            };
        }
        SplitProgress {
            share: self.sample.split_share(&Vec::new()),
            if_accepted: self
                .draft
                .as_ref()
                .map(|draft| self.sample.split_share(draft.spans())),
        }
    }

    pub fn residual_summary(&self) -> ResidualSummary {
        self.sample.residual_summary()
    }

    pub fn residual_share_if_accepted(&self) -> Option<f64> {
        let draft = self.draft.as_ref()?;
        Some(self.sample.non_empty_residual_share_with(draft.spans()))
    }

    pub fn residual_hint(&self) -> Option<ResidualHint> {
        let recipe = &self.state.recipe;
        if recipe.steps.is_empty() || recipe.has_named_residual() {
            return None;
        }
        self.sample.residual_hint()
    }

    pub fn finish(mut self) -> Result<Recipe> {
        let residual_share = self.sample.non_empty_residual_share();
        let steps = self.state.recipe.steps.len();
        self.log
            .session_ended(self.decisions, steps, residual_share)?;
        Ok(self.state.recipe)
    }

    fn manual_step(&self, kind: StepKind, name: &str, pattern: &str) -> Step {
        let source = &self.state.recipe.input.column;
        Step::with_rule(kind, name, source, RuleDefinition::pattern(pattern))
            .with_missing_value(&self.settings.missing_value)
    }

    pub fn check_column_name(&self, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(SplitterError::decision("a column name must not be empty"));
        }
        let recipe = self.recipe_beside_draft();
        let is_taken = self
            .input
            .headers
            .iter()
            .map(String::as_str)
            .chain(recipe.output_columns())
            .chain([recipe.output.residual_column.as_str()])
            .any(|existing| existing == name);
        if is_taken {
            return Err(SplitterError::decision(format!(
                "the column name '{name}' is already in use"
            )));
        }
        Ok(name.to_string())
    }

    /// The open rule's step, unless it has no pattern yet and so nothing to measure.
    fn measurable_rule(&self) -> Option<&Step> {
        self.draft
            .as_ref()
            .filter(|draft| !draft.is_blank())
            .map(RuleDraft::step)
    }

    /// The recipe the open rule is measured against: without the step it changes, if any.
    fn recipe_beside_draft(&self) -> std::borrow::Cow<'_, Recipe> {
        let edited = self.draft.as_ref().and_then(RuleDraft::edited_step);
        match edited {
            Some(id) => std::borrow::Cow::Owned(self.state.recipe.without_step(id)),
            None => std::borrow::Cow::Borrowed(&self.state.recipe),
        }
    }

    fn require_draft(&self) -> Result<&RuleDraft> {
        self.draft.as_ref().ok_or_else(Self::no_open_proposal)
    }

    fn edit_draft(
        &mut self,
        edit: impl FnOnce(&mut RuleDraft, &WorkingSample) -> Result<()>,
    ) -> Result<()> {
        let draft = self.draft.as_mut().ok_or_else(Self::no_open_proposal)?;
        edit(draft, &self.sample)
    }

    fn no_open_proposal() -> SplitterError {
        SplitterError::decision("there is no open proposal")
    }

    fn decide_on_proposal(
        &mut self,
        decision: Decision,
        change: impl FnOnce(&mut SessionState, &Proposal),
    ) -> Result<()> {
        let queued =
            self.require_draft()?.queued().cloned().ok_or_else(|| {
                SplitterError::decision("only a proposal can be declined or skipped")
            })?;
        self.decide(|session| {
            session.remember();
            change(&mut session.state, queued.proposal());
            session.conclude(decision, Some(&queued), DecisionDetails::default())
        })
    }

    /// Runs a decision completely or not at all: on any error the session is as it was before.
    fn decide<T>(&mut self, decision: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let before = Checkpoint::of(self);
        let decided = decision(self);
        if decided.is_err() {
            before.restore(self);
        }
        decided
    }

    fn remember(&mut self) {
        self.history.push(self.state.clone());
    }

    /// Recomputes the proposals for the changed recipe, then logs the decision.
    fn conclude(
        &mut self,
        decision: Decision,
        proposal: Option<&QueuedProposal>,
        details: DecisionDetails,
    ) -> Result<()> {
        self.refresh()?;
        self.log.decided(decision, proposal, details)?;
        self.decisions += 1;
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        self.draft = None;
        self.sample.apply(&self.state.recipe)?;
        let state = &self.state;
        let ranked = self.sample.propose(|id| state.excludes(id));
        self.queue = ProposalQueue::arranged(ranked, &self.state.skipped);
        self.show_front()
    }

    fn show_front(&mut self) -> Result<()> {
        let source = &self.state.recipe.input.column;
        let missing_value = &self.settings.missing_value;
        match self
            .queue
            .front()
            .map(|queued| queued.draft(source, missing_value))
        {
            Some(draft) => self.open_draft(draft),
            None => self.close_draft(),
        }
    }

    /// Makes the draft the open rule, measured on the recipe beside it.
    fn open_draft(&mut self, draft: RuleDraft) -> Result<()> {
        let was_beside = self
            .draft
            .as_ref()
            .and_then(RuleDraft::edited_step)
            .cloned();
        self.draft = Some(draft);
        let is_beside = self
            .draft
            .as_ref()
            .and_then(RuleDraft::edited_step)
            .cloned();
        if was_beside != is_beside {
            let recipe = self.recipe_beside_draft().into_owned();
            self.sample.apply(&recipe)?;
        }
        let measured = self.draft.take().map(|draft| draft.measured(&self.sample));
        self.draft = measured.transpose()?;
        match self.draft.as_ref().and_then(RuleDraft::queued) {
            Some(queued) => self.log.proposal_shown(queued),
            None => Ok(()),
        }
    }

    fn close_draft(&mut self) -> Result<()> {
        let was_beside = self
            .draft
            .take()
            .and_then(|draft| draft.edited_step().cloned());
        if was_beside.is_some() {
            self.sample.apply(&self.state.recipe)?;
        }
        Ok(())
    }
}
