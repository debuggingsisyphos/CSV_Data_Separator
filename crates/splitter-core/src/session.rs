use crate::csv_source::{ColumnSample, CsvSource};
use crate::decision_log::{Decision, DecisionDetails, DecisionLog};
use crate::draft::{ProposalDraft, ProposalQueue, VocabularyEntry};
use crate::error::{Result, SplitterError};
use crate::identity::{ContentHash, ProposalId, StepId};
use crate::project::{ProjectConfig, ProposalSettings};
use crate::proposal::{AnalyzedSample, PatternStats, Proposal, ProposalEngine};
use crate::recipe::Recipe;
use crate::rule::RuleDefinition;
use crate::step::{OnMultiple, Origin, Provenance, Step, StepKind, ValueRange};
use crate::text::Tokenizer;
use crate::working_sample::{Preview, ResidualHint, ResidualSummary, WorkingSample};
use std::collections::BTreeSet;
use std::path::Path;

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

#[derive(Debug, Clone)]
struct SessionState {
    recipe: Recipe,
    soft_declined: BTreeSet<ProposalId>,
    skipped: Vec<ProposalId>,
}

impl SessionState {
    fn excludes(&self, id: &ProposalId) -> bool {
        self.recipe.is_declined(id) || self.soft_declined.contains(id)
    }

    fn skip(&mut self, id: &ProposalId) {
        self.skipped.retain(|skipped| skipped != id);
        self.skipped.push(id.clone());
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
}

impl ReviewSession {
    pub fn start(
        sample: &ColumnSample,
        input: SessionInput,
        recipe: Recipe,
        config: &ProjectConfig,
        base_dir: &Path,
        mut log: DecisionLog,
    ) -> Result<Self> {
        recipe.validate_against(&input.headers)?;
        if sample.column() != recipe.input.column {
            return Err(SplitterError::InvalidRecipe(format!(
                "the sample comes from column '{}', but the recipe reads column '{}'",
                sample.column(),
                recipe.input.column
            )));
        }
        let engine =
            ProposalEngine::standard(config.proposals.clone(), &recipe.input.column, base_dir);
        let analyzed = AnalyzedSample::analyze(sample, &Tokenizer::default());
        let working = WorkingSample::new(analyzed, engine, &recipe)?;
        log.session_started(&input, &recipe.input.column)?;
        let mut session = Self {
            input,
            settings: config.proposals.clone(),
            sample: working,
            state: SessionState {
                recipe,
                soft_declined: BTreeSet::new(),
                skipped: Vec::new(),
            },
            history: Vec::new(),
            queue: ProposalQueue::default(),
            draft: None,
            log,
            decisions: 0,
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

    pub fn current(&self) -> Option<&ProposalDraft> {
        self.draft.as_ref()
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
        let (draft, sample) = self.draft_and_sample()?;
        draft.edit_pattern(sample, pattern)
    }

    pub fn set_unless(&mut self, unless: Option<&str>) -> Result<()> {
        let (draft, sample) = self.draft_and_sample()?;
        draft.set_unless(sample, unless)
    }

    pub fn set_range(&mut self, range: Option<ValueRange>) -> Result<()> {
        let (draft, sample) = self.draft_and_sample()?;
        draft.set_range(sample, range)
    }

    pub fn suggested_range(&self) -> Result<Option<ValueRange>> {
        self.require_draft()?.suggested_range(&self.sample)
    }

    pub fn set_on_multiple(&mut self, mode: OnMultiple) -> Result<()> {
        let (draft, sample) = self.draft_and_sample()?;
        draft.set_on_multiple(sample, mode)
    }

    pub fn set_missing_value(&mut self, value: &str) -> Result<()> {
        let (draft, sample) = self.draft_and_sample()?;
        draft.set_missing_value(sample, value)
    }

    pub fn vocabulary(&self) -> Result<Vec<VocabularyEntry>> {
        self.require_draft()?.vocabulary(&self.sample)
    }

    pub fn keep_values(&mut self, keep: &[String]) -> Result<()> {
        let (draft, sample) = self.draft_and_sample()?;
        draft.keep_values(sample, keep)
    }

    pub fn accept(&mut self, name: &str) -> Result<StepId> {
        let draft = self.require_draft()?.clone();
        let name = self.checked_column_name(name)?;
        let step = draft.finished_step(&name, self.log.user());
        self.remember();
        let step_id = self.state.recipe.add_step(step);
        let details = DecisionDetails {
            edited_pattern: draft.edited_pattern(),
            step_id: Some(step_id.clone()),
            column_name: Some(name),
        };
        self.conclude(Decision::Accept, Some(&draft), details)?;
        Ok(step_id)
    }

    pub fn ignore(&mut self) -> Result<StepId> {
        let draft = self.require_draft()?.clone();
        let step = draft
            .finished_step("", self.log.user())
            .into_noise_removal();
        self.remember();
        let step_id = self.state.recipe.add_step(step);
        let details = DecisionDetails {
            edited_pattern: draft.edited_pattern(),
            step_id: Some(step_id.clone()),
            column_name: None,
        };
        self.conclude(Decision::Ignore, Some(&draft), details)?;
        Ok(step_id)
    }

    pub fn hard_decline(&mut self) -> Result<()> {
        let draft = self.require_draft()?.clone();
        let declined = draft.declined_by(self.log.user());
        self.remember();
        self.state
            .recipe
            .decline(draft.proposal().id.clone(), declined);
        self.conclude(
            Decision::HardDecline,
            Some(&draft),
            DecisionDetails::default(),
        )
    }

    pub fn soft_decline(&mut self) -> Result<()> {
        let draft = self.require_draft()?.clone();
        self.remember();
        self.state.soft_declined.insert(draft.proposal().id.clone());
        self.conclude(
            Decision::SoftDecline,
            Some(&draft),
            DecisionDetails::default(),
        )
    }

    pub fn skip(&mut self) -> Result<()> {
        let draft = self.require_draft()?.clone();
        self.remember();
        self.state.skip(&draft.proposal().id);
        self.conclude(Decision::Skip, Some(&draft), DecisionDetails::default())
    }

    pub fn add_manual(&mut self, kind: StepKind, name: &str, pattern: &str) -> Result<StepId> {
        let column_name = kind
            .produces_column()
            .then(|| self.checked_column_name(name))
            .transpose()?;
        let mut step = self.manual_step(kind, column_name.as_deref().unwrap_or_default(), pattern);
        let (stats, _) = self.sample.measure(&step)?;
        *step.provenance_mut() = Provenance {
            origin: Some(Origin::now(Origin::MANUAL_PROPOSER, None, self.log.user())),
            stats: Some(stats.creation_stats()),
        };
        self.remember();
        let step_id = self.state.recipe.add_step(step);
        let details = DecisionDetails {
            edited_pattern: Some(pattern.to_string()),
            step_id: Some(step_id.clone()),
            column_name,
        };
        self.conclude(Decision::Manual, None, details)?;
        Ok(step_id)
    }

    pub fn name_residual(&mut self, name: &str) -> Result<()> {
        let name = self.checked_column_name(name)?;
        self.remember();
        self.state.recipe.output.residual_column = name.clone();
        let details = DecisionDetails {
            column_name: Some(name),
            ..DecisionDetails::default()
        };
        self.conclude(Decision::NameResidual, None, details)
    }

    pub fn undo(&mut self) -> Result<()> {
        let previous = self
            .history
            .pop()
            .ok_or_else(|| SplitterError::decision("there is nothing to undo"))?;
        self.state = previous;
        self.conclude(Decision::Undo, None, DecisionDetails::default())
    }

    pub fn preview(&self, rows: usize) -> Result<Preview> {
        self.sample
            .preview(self.draft.as_ref().map(ProposalDraft::step), rows)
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
        let mut step = Step::with_rule(
            kind,
            name,
            &self.state.recipe.input.column,
            RuleDefinition::pattern(pattern),
        );
        if let Some(extraction) = step.value_extraction_mut() {
            extraction.missing_value = self.settings.missing_value.clone();
        }
        step
    }

    fn checked_column_name(&self, name: &str) -> Result<String> {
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
        self.draft
            .as_ref()
            .ok_or_else(|| SplitterError::decision("there is no open proposal"))
    }

    fn draft_and_sample(&mut self) -> Result<(&mut ProposalDraft, &WorkingSample)> {
        let draft = self
            .draft
            .as_mut()
            .ok_or_else(|| SplitterError::decision("there is no open proposal"))?;
        Ok((draft, &self.sample))
    }

    fn remember(&mut self) {
        self.history.push(self.state.clone());
    }

    fn conclude(
        &mut self,
        decision: Decision,
        draft: Option<&ProposalDraft>,
        details: DecisionDetails,
    ) -> Result<()> {
        self.log.decided(decision, draft, details)?;
        self.decisions += 1;
        self.refresh()
    }

    fn refresh(&mut self) -> Result<()> {
        self.sample.apply(&self.state.recipe)?;
        let state = &self.state;
        let ranked = self.sample.propose(|id| state.excludes(id));
        self.queue = ProposalQueue::arranged(ranked, &self.state.skipped);
        self.show_front()
    }

    fn show_front(&mut self) -> Result<()> {
        self.draft = self.fresh_draft();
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
