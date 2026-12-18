use crate::csv_source::{ColumnSample, CsvSource};
use crate::decision_log::{Decision, DecisionDetails, DecisionLog};
use crate::draft::{CorrectionEntry, ProposalDraft, ProposalQueue, VocabularyEntry};
use crate::error::{Result, SplitterError};
use crate::identity::{ContentHash, ProposalId, StepId};
use crate::project::{ProjectConfig, ProposalSettings};
use crate::proposal::{AnalyzedSample, PatternStats, Proposal, ProposalEngine};
use crate::recipe::Recipe;
use crate::rule::RuleDefinition;
use crate::step::{OnMultiple, Origin, Provenance, Step, StepKind, ValueRange};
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

    fn remember_decline(&mut self, draft: &ProposalDraft, for_good: bool) {
        self.declined.push(SessionDecline {
            id: draft.proposal().id.clone(),
            display: draft.proposal().candidate.display.clone(),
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
    draft: Option<ProposalDraft>,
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
    draft: Option<ProposalDraft>,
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
            .and_then(|draft| self.prepared_step(&draft.proposal().id))
            .is_some_and(PreparedStep::ignores)
    }

    pub fn current(&self) -> Option<&ProposalDraft> {
        self.draft.as_ref()
    }

    pub fn open_proposals(&self) -> impl Iterator<Item = &Proposal> {
        self.queue.proposals()
    }

    pub fn declined(&self) -> &[SessionDecline] {
        &self.state.declined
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
            .map_or(&[], |draft| draft.proposal().alternatives.as_slice())
    }

    pub fn next_alternative(&mut self) -> Result<()> {
        if !self.queue.switch_to_next_alternative() {
            return Err(SplitterError::decision("this proposal has no alternatives"));
        }
        self.show_front()
    }

    pub fn discard_edits(&mut self) -> Result<()> {
        self.require_draft()?;
        self.draft = self.fresh_draft();
        Ok(())
    }

    pub fn evaluate_pattern(&self, kind: StepKind, pattern: &str) -> Result<PatternStats> {
        let step = self.manual_step(kind, "", pattern);
        Ok(self.sample.measure(&step)?.0)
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

    pub fn accept(&mut self, name: &str) -> Result<StepId> {
        let draft = self.require_draft()?.clone();
        let name = self.check_column_name(name)?;
        let step = draft.finished_step(&self.sample, &name, self.log.user())?;
        let edited_pattern = draft.edited_pattern();
        self.record_step(
            Decision::Accept,
            Some(&draft),
            step,
            edited_pattern,
            Some(name),
        )
    }

    pub fn ignore(&mut self) -> Result<StepId> {
        let draft = self.require_draft()?.clone();
        let step = draft
            .finished_step(&self.sample, "", self.log.user())?
            .into_noise_removal();
        let edited_pattern = draft.edited_pattern();
        self.record_step(Decision::Ignore, Some(&draft), step, edited_pattern, None)
    }

    pub fn hard_decline(&mut self) -> Result<()> {
        let user = self.log.user().to_string();
        self.decide_on_draft(Decision::HardDecline, |state, draft| {
            state
                .recipe
                .decline(draft.proposal().id.clone(), draft.declined_by(&user));
            state.remember_decline(draft, true);
        })
    }

    pub fn soft_decline(&mut self) -> Result<()> {
        self.decide_on_draft(Decision::SoftDecline, |state, draft| {
            state.remember_decline(draft, false);
        })
    }

    pub fn skip(&mut self) -> Result<()> {
        self.decide_on_draft(Decision::Skip, |state, draft| {
            state.skip(&draft.proposal().id)
        })
    }

    pub fn add_manual(&mut self, kind: StepKind, name: &str, pattern: &str) -> Result<StepId> {
        let column_name = kind
            .produces_column()
            .then(|| self.check_column_name(name))
            .transpose()?;
        let mut step = self.manual_step(kind, column_name.as_deref().unwrap_or_default(), pattern);
        let (stats, _) = self.sample.measure(&step)?;
        *step.provenance_mut() = Provenance {
            origin: Some(Origin::now(Origin::MANUAL_PROPOSER, None, self.log.user())),
            stats: Some(stats.creation_stats()),
        };
        let edited_pattern = Some(pattern.to_string());
        self.record_step(Decision::Manual, None, step, edited_pattern, column_name)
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
        let proposed = self.draft.as_ref().map(ProposalDraft::step);
        self.sample.preview(proposed, rows, selection)
    }

    /// Every row of the column, split with the recipe so far and the open rule.
    pub fn whole_column(&self) -> Result<WholeColumn> {
        self.sample.whole_column(
            Arc::clone(&self.whole_column),
            self.state.recipe.input.clone(),
            self.draft.as_ref().map(ProposalDraft::step),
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
        let recipe = &self.state.recipe;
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

    fn require_draft(&self) -> Result<&ProposalDraft> {
        self.draft.as_ref().ok_or_else(Self::no_open_proposal)
    }

    fn edit_draft(
        &mut self,
        edit: impl FnOnce(&mut ProposalDraft, &WorkingSample) -> Result<()>,
    ) -> Result<()> {
        let draft = self.draft.as_mut().ok_or_else(Self::no_open_proposal)?;
        edit(draft, &self.sample)
    }

    fn no_open_proposal() -> SplitterError {
        SplitterError::decision("there is no open proposal")
    }

    fn record_step(
        &mut self,
        decision: Decision,
        draft: Option<&ProposalDraft>,
        step: Step,
        edited_pattern: Option<String>,
        column_name: Option<String>,
    ) -> Result<StepId> {
        self.decide(|session| {
            session.remember();
            let step_id = session.state.recipe.add_step(step);
            let details = DecisionDetails {
                edited_pattern,
                step_id: Some(step_id.clone()),
                column_name,
            };
            session.conclude(decision, draft, details)?;
            Ok(step_id)
        })
    }

    fn decide_on_draft(
        &mut self,
        decision: Decision,
        change: impl FnOnce(&mut SessionState, &ProposalDraft),
    ) -> Result<()> {
        let draft = self.require_draft()?.clone();
        self.decide(|session| {
            session.remember();
            change(&mut session.state, &draft);
            session.conclude(decision, Some(&draft), DecisionDetails::default())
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
        draft: Option<&ProposalDraft>,
        details: DecisionDetails,
    ) -> Result<()> {
        self.refresh()?;
        self.log.decided(decision, draft, details)?;
        self.decisions += 1;
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        self.sample.apply(&self.state.recipe)?;
        let state = &self.state;
        let ranked = self.sample.propose(|id| state.excludes(id));
        self.queue = ProposalQueue::arranged(ranked, &self.state.skipped);
        self.show_front()
    }

    fn show_front(&mut self) -> Result<()> {
        self.draft = self
            .fresh_draft()
            .map(|draft| draft.measured(&self.sample))
            .transpose()?;
        match &self.draft {
            Some(draft) => self.log.proposal_shown(draft),
            None => Ok(()),
        }
    }

    fn fresh_draft(&self) -> Option<ProposalDraft> {
        self.queue.front().map(|queued| {
            queued.draft(
                &self.state.recipe.input.column,
                &self.settings.missing_value,
            )
        })
    }
}
