use crate::decision_log::Decision;
use crate::error::{Result, SplitterError};
use crate::identity::{ProposalId, StepId};
use crate::proposal::{Correction, PatternStats, Proposal, RowSpans, ValueCount};
use crate::rule::RuleDefinition;
use crate::step::{OnMultiple, Origin, Provenance, Step, StepKind, ValueExtraction, ValueRange};
use crate::working_sample::WorkingSample;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VocabularyEntry {
    pub value: String,
    pub rows: usize,
    pub kept: bool,
}

/// A misspelling the draft corrects, and whether the person lets it be corrected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorrectionEntry {
    pub correction: Correction,
    pub kept: bool,
}

/// An edited regex before it is used: the figures it would have, and what it would cost.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternEdit {
    pub stats: PatternStats,
    pub stops_correcting_typos: bool,
}

/// Where an open rule comes from: a proposal, the person's own idea, or a step of the recipe.
#[derive(Debug, Clone)]
pub enum DraftOrigin {
    Proposal(Box<QueuedProposal>),
    Manual,
    AcceptedStep(StepId),
}

/// The rule open in the review: whatever it starts from, it is refined with the same edits
/// and accepted as a value, yes/no or noise step.
#[derive(Debug, Clone)]
pub struct RuleDraft {
    origin: DraftOrigin,
    start: Step,
    step: Step,
    set_aside: Vec<Step>,
    stats: PatternStats,
    spans: RowSpans,
}

impl RuleDraft {
    fn new(origin: DraftOrigin, start: Step) -> Self {
        Self {
            origin,
            step: start.clone(),
            start,
            set_aside: Vec::new(),
            stats: PatternStats::default(),
            spans: RowSpans::new(),
        }
    }

    pub(crate) fn manual(kind: StepKind, source: &str, missing_value: &str) -> Self {
        let blank = Step::with_rule(kind, "", source, RuleDefinition::default())
            .with_missing_value(missing_value);
        Self::new(DraftOrigin::Manual, blank)
    }

    pub(crate) fn of_step(id: StepId, step: Step) -> Self {
        Self::new(DraftOrigin::AcceptedStep(id), step)
    }

    pub fn origin(&self) -> &DraftOrigin {
        &self.origin
    }

    pub fn proposal(&self) -> Option<&Proposal> {
        self.queued().map(QueuedProposal::proposal)
    }

    pub(crate) fn queued(&self) -> Option<&QueuedProposal> {
        match &self.origin {
            DraftOrigin::Proposal(queued) => Some(queued.as_ref()),
            DraftOrigin::Manual | DraftOrigin::AcceptedStep(_) => None,
        }
    }

    /// The recipe step this draft changes, if it changes one.
    pub fn edited_step(&self) -> Option<&StepId> {
        match &self.origin {
            DraftOrigin::AcceptedStep(id) => Some(id),
            DraftOrigin::Proposal(_) | DraftOrigin::Manual => None,
        }
    }

    pub fn kind(&self) -> StepKind {
        self.step.kind()
    }

    /// How the rule is shown: the proposal's own words, else the rule's pattern.
    pub fn display(&self) -> String {
        match self.proposal() {
            Some(proposal) => proposal.candidate.display.clone(),
            None => self.step.rule().describe(),
        }
    }

    /// Who first proposed the rule.
    pub fn proposer(&self) -> &str {
        match (&self.origin, &self.start.provenance().origin) {
            (DraftOrigin::Proposal(queued), _) => queued.proposal().candidate.proposer,
            (DraftOrigin::AcceptedStep(_), Some(origin)) => &origin.proposer,
            (DraftOrigin::AcceptedStep(_) | DraftOrigin::Manual, _) => Origin::MANUAL_PROPOSER,
        }
    }

    /// The column name to offer: the proposal's suggestion or the name the step has.
    pub fn suggested_name(&self) -> Option<&str> {
        match &self.origin {
            DraftOrigin::Proposal(queued) => queued.proposal().candidate.suggested_name.as_deref(),
            DraftOrigin::AcceptedStep(_) => self.start.output_column(),
            DraftOrigin::Manual => None,
        }
    }

    pub fn extracts_values(&self) -> bool {
        self.kind() == StepKind::ExtractValue
    }

    /// Whether the rule started from a list of values the person can choose from.
    pub fn has_vocabulary(&self) -> bool {
        self.start.rule().values.is_some()
    }

    /// Whether the rule has neither a pattern nor values yet, as a new own rule.
    pub fn is_blank(&self) -> bool {
        self.step.rule().is_blank()
    }

    pub fn step(&self) -> &Step {
        &self.step
    }

    pub fn stats(&self) -> &PatternStats {
        &self.stats
    }

    pub(crate) fn spans(&self) -> &RowSpans {
        &self.spans
    }

    pub fn is_edited(&self) -> bool {
        self.step != self.start
    }

    /// The decision accepting this draft is, for the log.
    pub(crate) fn acceptance(&self) -> Decision {
        match (&self.origin, self.kind()) {
            (DraftOrigin::Proposal(_), StepKind::Ignore) => Decision::Ignore,
            (DraftOrigin::Proposal(_), _) => Decision::Accept,
            (DraftOrigin::Manual, _) => Decision::Manual,
            (DraftOrigin::AcceptedStep(_), _) => Decision::EditStep,
        }
    }

    pub(crate) fn edited_pattern(&self) -> Option<String> {
        let changed = match self.origin {
            DraftOrigin::Manual => true,
            DraftOrigin::Proposal(_) | DraftOrigin::AcceptedStep(_) => {
                self.step.rule() != self.start.rule()
            }
        };
        changed.then(|| self.step.rule().describe())
    }

    /// Makes the draft a step of another type; the settings only the old type has are set
    /// aside and come back when the draft returns to that type.
    pub(crate) fn set_kind(
        &mut self,
        sample: &WorkingSample,
        kind: StepKind,
        missing_value: &str,
    ) -> Result<()> {
        if kind == self.kind() {
            return Ok(());
        }
        let mut changed = match self.set_aside.iter().position(|step| step.kind() == kind) {
            Some(position) => self.set_aside.remove(position),
            None => {
                let name = self.step.output_column().unwrap_or_default();
                Step::with_rule(kind, name, self.step.source(), RuleDefinition::default())
                    .with_missing_value(missing_value)
            }
        };
        *changed.rule_mut() = self.step.rule().clone();
        changed.read_from(self.step.source());
        *changed.provenance_mut() = self.step.provenance().clone();
        let (stats, spans) = Self::measure(sample, &changed)?;
        let previous = std::mem::replace(&mut self.step, changed);
        self.set_aside.push(previous);
        self.stats = stats;
        self.spans = spans;
        Ok(())
    }

    /// Makes the rule read another column.
    pub(crate) fn read_from(&mut self, sample: &WorkingSample, column: &str) -> Result<()> {
        self.revise(sample, |step| {
            step.read_from(column);
            Ok(())
        })
    }

    pub(crate) fn edit_pattern(&mut self, sample: &WorkingSample, pattern: &str) -> Result<()> {
        let pattern = Some(pattern.trim()).filter(|pattern| !pattern.is_empty());
        let edited = self.edited_rule();
        self.revise(sample, |step| {
            *step.rule_mut() = match pattern {
                Some(pattern) => edited.with_edited_pattern(pattern),
                None => RuleDefinition::default().with_unless(edited.unless.clone()),
            };
            Ok(())
        })
    }

    /// The rule a regex edit starts from: the list of values the draft was opened with, also
    /// after an edit that made it a plain regex, so that a later edit can lead back to it.
    fn edited_rule(&self) -> RuleDefinition {
        let current = self.step.rule();
        if current.values.is_some() || self.start.rule().values.is_none() {
            return current.clone();
        }
        self.start
            .rule()
            .clone()
            .with_unless(current.unless.clone())
    }

    /// What editing the regex this way would make of the rule.
    pub(crate) fn try_pattern(&self, sample: &WorkingSample, pattern: &str) -> Result<PatternEdit> {
        let mut edited = self.clone();
        edited.edit_pattern(sample, pattern)?;
        let corrects_typos = |draft: &Self| draft.step.rule().tolerates_typos();
        Ok(PatternEdit {
            stops_correcting_typos: corrects_typos(self) && !corrects_typos(&edited),
            stats: edited.stats,
        })
    }

    pub(crate) fn set_unless(
        &mut self,
        sample: &WorkingSample,
        unless: Option<&str>,
    ) -> Result<()> {
        let unless = unless.map(str::trim).filter(|unless| !unless.is_empty());
        self.revise(sample, |step| {
            step.rule_mut().unless = unless.map(str::to_string);
            Ok(())
        })
    }

    pub(crate) fn set_range(
        &mut self,
        sample: &WorkingSample,
        range: Option<ValueRange>,
    ) -> Result<()> {
        if range.is_some_and(|range| range.min > range.max) {
            return Err(SplitterError::decision(
                "the range minimum must not exceed its maximum",
            ));
        }
        let range = match range {
            Some(range) => {
                let values = self.unbounded_values(sample)?;
                Some(range.reading_like(values.iter().map(|count| count.value.as_str())))
            }
            None => None,
        };
        self.revise_value_extraction(sample, |extraction| extraction.range = range)
    }

    pub(crate) fn suggested_range(&self, sample: &WorkingSample) -> Result<Option<ValueRange>> {
        let values = self.unbounded_values(sample)?;
        Ok(ValueRange::spanning_typical(
            values
                .iter()
                .map(|count| (count.value.as_str(), count.rows)),
        ))
    }

    /// The values the step finds when no range holds any back.
    fn unbounded_values(&self, sample: &WorkingSample) -> Result<Vec<ValueCount>> {
        if self.is_blank() {
            return Ok(Vec::new());
        }
        let mut unbounded = self.step.clone();
        if let Some(extraction) = unbounded.value_extraction_mut() {
            extraction.range = None;
        }
        sample.value_counts(&unbounded)
    }

    pub(crate) fn set_on_multiple(
        &mut self,
        sample: &WorkingSample,
        mode: OnMultiple,
    ) -> Result<()> {
        self.revise_value_extraction(sample, |extraction| extraction.on_multiple = mode)
    }

    pub(crate) fn set_missing_value(&mut self, sample: &WorkingSample, value: &str) -> Result<()> {
        self.revise_value_extraction(sample, |extraction| {
            extraction.missing_value = value.to_string()
        })
    }

    pub(crate) fn vocabulary(&self, sample: &WorkingSample) -> Result<Vec<VocabularyEntry>> {
        let offered = self.offered_values()?;
        let kept = self.step.rule().values.clone().unwrap_or_default();
        let mut unfiltered = self.step.clone();
        unfiltered.rule_mut().values = Some(offered.clone());
        let counts = sample.value_counts(&unfiltered)?;
        Ok(offered
            .iter()
            .map(|value| VocabularyEntry {
                value: value.clone(),
                rows: counts
                    .iter()
                    .find(|count| count.value == *value)
                    .map_or(0, |count| count.rows),
                kept: kept.contains(value),
            })
            .collect())
    }

    pub(crate) fn keep_values(&mut self, sample: &WorkingSample, keep: &[String]) -> Result<()> {
        let kept: Vec<String> = self
            .offered_values()?
            .iter()
            .filter(|value| keep.contains(value))
            .cloned()
            .collect();
        if kept.is_empty() {
            return Err(SplitterError::decision(
                "keep at least one value of the vocabulary",
            ));
        }
        self.revise(sample, |step| {
            step.rule_mut().values = Some(kept);
            Ok(())
        })
    }

    /// The corrections in the sample, also those the person took back.
    pub(crate) fn corrections(&self, sample: &WorkingSample) -> Result<Vec<CorrectionEntry>> {
        if !self.step.rule().tolerates_typos() {
            return Ok(Vec::new());
        }
        let mut unfiltered = self.step.clone();
        let not_typos = std::mem::take(&mut unfiltered.rule_mut().not_typo);
        Ok(sample
            .corrections(&unfiltered)?
            .into_iter()
            .map(|correction| CorrectionEntry {
                kept: !not_typos
                    .iter()
                    .any(|written| written.eq_ignore_ascii_case(&correction.written)),
                correction,
            })
            .collect())
    }

    pub(crate) fn keep_corrections(
        &mut self,
        sample: &WorkingSample,
        keep: &[String],
    ) -> Result<()> {
        let not_typos: Vec<String> = self
            .corrections(sample)?
            .into_iter()
            .map(|entry| entry.correction.written)
            .filter(|written| !keep.contains(written))
            .collect();
        self.revise(sample, |step| {
            step.rule_mut().not_typo = not_typos;
            Ok(())
        })
    }

    /// Goes back to the rule as it was opened.
    pub(crate) fn discard_edits(&mut self, sample: &WorkingSample) -> Result<()> {
        let (stats, spans) = Self::measure(sample, &self.start)?;
        self.step = self.start.clone();
        self.set_aside.clear();
        self.stats = stats;
        self.spans = spans;
        Ok(())
    }

    /// The step as the recipe keeps it: the corrections the person saw become aliases.
    pub(crate) fn finished_step(
        &self,
        sample: &WorkingSample,
        name: &str,
        user: &str,
    ) -> Result<Step> {
        if self.is_blank() {
            return Err(SplitterError::decision("the rule needs a pattern"));
        }
        let mut step = self.step.clone();
        for entry in self
            .corrections(sample)?
            .into_iter()
            .filter(|entry| entry.kept)
        {
            let correction = entry.correction;
            step.rule_mut()
                .aliases
                .insert(correction.written, correction.value);
        }
        step.rename(name);
        *step.provenance_mut() = Provenance {
            origin: Some(self.finished_origin(user)),
            stats: Some(self.stats.creation_stats()),
        };
        Ok(step)
    }

    fn finished_origin(&self, user: &str) -> Origin {
        match &self.origin {
            DraftOrigin::Proposal(queued) => {
                let proposal = queued.proposal();
                Origin::now(proposal.candidate.proposer, Some(proposal.id.clone()), user)
            }
            DraftOrigin::AcceptedStep(_) => self
                .start
                .provenance()
                .origin
                .clone()
                .unwrap_or_else(|| Origin::now(Origin::MANUAL_PROPOSER, None, user)),
            DraftOrigin::Manual => Origin::now(Origin::MANUAL_PROPOSER, None, user),
        }
    }

    /// The values the draft was opened with and those added to its regex since.
    fn offered_values(&self) -> Result<Vec<String>> {
        let mut offered = self
            .start
            .rule()
            .values
            .clone()
            .ok_or_else(|| SplitterError::decision("only category rules have a vocabulary"))?;
        for value in self.step.rule().values.iter().flatten() {
            if !offered.contains(value) {
                offered.push(value.clone());
            }
        }
        Ok(offered)
    }

    /// The draft with its statistics measured on the sample as the recipe stands now.
    pub(crate) fn measured(mut self, sample: &WorkingSample) -> Result<Self> {
        self.revise(sample, |_| Ok(()))?;
        Ok(self)
    }

    fn measure(sample: &WorkingSample, step: &Step) -> Result<(PatternStats, RowSpans)> {
        if step.rule().is_blank() {
            return Ok((PatternStats::default(), RowSpans::new()));
        }
        sample.measure(step)
    }

    fn revise(
        &mut self,
        sample: &WorkingSample,
        edit: impl FnOnce(&mut Step) -> Result<()>,
    ) -> Result<()> {
        let mut step = self.step.clone();
        edit(&mut step)?;
        let (stats, spans) = Self::measure(sample, &step)?;
        self.step = step;
        self.stats = stats;
        self.spans = spans;
        Ok(())
    }

    fn revise_value_extraction(
        &mut self,
        sample: &WorkingSample,
        edit: impl FnOnce(&mut ValueExtraction),
    ) -> Result<()> {
        self.revise(sample, |step| {
            let extraction = step
                .value_extraction_mut()
                .ok_or_else(|| SplitterError::decision("only value rules have this setting"))?;
            edit(extraction);
            Ok(())
        })
    }
}

/// A proposal waiting in the review, with its place in the ranking.
#[derive(Debug, Clone)]
pub struct QueuedProposal {
    rank: usize,
    proposal: Proposal,
}

impl QueuedProposal {
    pub fn proposal(&self) -> &Proposal {
        &self.proposal
    }

    pub fn rank(&self) -> usize {
        self.rank
    }

    pub(crate) fn draft(&self, missing_value: &str) -> RuleDraft {
        let step = self
            .proposal
            .candidate
            .provisional_step(&self.proposal.source, missing_value);
        RuleDraft::new(DraftOrigin::Proposal(Box::new(self.clone())), step)
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ProposalQueue {
    entries: Vec<QueuedProposal>,
}

impl ProposalQueue {
    /// The proposals of every searched column, each column's in their ranking; those for the
    /// column the person works on come first, skipped ones last.
    pub(crate) fn arranged(
        ranked_by_source: Vec<Vec<Proposal>>,
        skipped: &[ProposalId],
        worked_on: &str,
    ) -> Self {
        let skip_position = |proposal: &Proposal| skipped.iter().position(|id| *id == proposal.id);
        let mut entries: Vec<QueuedProposal> = ranked_by_source
            .into_iter()
            .flat_map(|ranked| ranked.into_iter().enumerate())
            .map(|(index, proposal)| QueuedProposal {
                rank: index + 1,
                proposal,
            })
            .collect();
        entries.sort_by_key(|entry| {
            let proposal = &entry.proposal;
            (skip_position(proposal), proposal.source != worked_on)
        });
        Self { entries }
    }

    pub(crate) fn front(&self) -> Option<&QueuedProposal> {
        self.entries.first()
    }

    pub(crate) fn proposals(&self) -> impl Iterator<Item = &Proposal> {
        self.entries.iter().map(|entry| &entry.proposal)
    }

    pub(crate) fn bring_to_front(&mut self, id: &ProposalId) -> bool {
        let Some(position) = self
            .entries
            .iter()
            .position(|entry| entry.proposal.id == *id)
        else {
            return false;
        };
        let entry = self.entries.remove(position);
        self.entries.insert(0, entry);
        true
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn switch_to_next_alternative(&mut self) -> bool {
        let Some(front) = self.entries.first_mut() else {
            return false;
        };
        let mut alternatives = std::mem::take(&mut front.proposal.alternatives);
        if alternatives.is_empty() {
            return false;
        }
        let next = alternatives.remove(0);
        let previous = std::mem::replace(&mut front.proposal, next);
        alternatives.push(previous);
        front.proposal.alternatives = alternatives;
        true
    }
}
