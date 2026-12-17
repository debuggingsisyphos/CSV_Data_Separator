use crate::error::{Result, SplitterError};
use crate::identity::{ProposalId, now_timestamp};
use crate::proposal::{Correction, PatternStats, Proposal, RowSpans, ValueCount};
use crate::recipe::DeclinedProposal;
use crate::rule::RuleDefinition;
use crate::step::{
    OnMultiple, Origin, ProposalKind, Provenance, Step, StepKind, ValueExtraction, ValueRange,
};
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

#[derive(Debug, Clone)]
pub struct ProposalDraft {
    proposal: Proposal,
    rank: usize,
    step: Step,
    stats: PatternStats,
    spans: RowSpans,
}

impl ProposalDraft {
    pub fn proposal(&self) -> &Proposal {
        &self.proposal
    }

    pub fn kind(&self) -> ProposalKind {
        self.proposal.candidate.kind
    }

    pub fn extracts_values(&self) -> bool {
        self.step.kind() == StepKind::ExtractValue
    }

    pub fn rank(&self) -> usize {
        self.rank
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
        self.step.rule() != &self.proposal.candidate.rule
    }

    pub(crate) fn edited_pattern(&self) -> Option<String> {
        self.is_edited().then(|| self.step.rule().describe())
    }

    pub(crate) fn edit_pattern(&mut self, sample: &WorkingSample, pattern: &str) -> Result<()> {
        self.revise(sample, |step| {
            let unless = step.rule().unless.clone();
            *step.rule_mut() = RuleDefinition::pattern(pattern).with_unless(unless);
            Ok(())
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
        unfiltered.rule_mut().values = Some(offered.to_vec());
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

    /// The step as the recipe keeps it: the corrections the person saw become aliases.
    pub(crate) fn finished_step(
        &self,
        sample: &WorkingSample,
        name: &str,
        user: &str,
    ) -> Result<Step> {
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
            origin: Some(Origin::now(
                self.proposal.candidate.proposer,
                Some(self.proposal.id.clone()),
                user,
            )),
            stats: Some(self.stats.creation_stats()),
        };
        Ok(step)
    }

    pub(crate) fn declined_by(&self, user: &str) -> DeclinedProposal {
        DeclinedProposal {
            kind: self.kind(),
            rule: self.proposal.candidate.rule.clone(),
            by: user.to_string(),
            at: now_timestamp(),
        }
    }

    fn offered_values(&self) -> Result<&[String]> {
        self.proposal
            .candidate
            .rule
            .values
            .as_deref()
            .ok_or_else(|| SplitterError::decision("only category proposals have a vocabulary"))
    }

    /// The draft with its statistics measured on the sample as the recipe stands now.
    pub(crate) fn measured(mut self, sample: &WorkingSample) -> Result<Self> {
        self.revise(sample, |_| Ok(()))?;
        Ok(self)
    }

    fn revise(
        &mut self,
        sample: &WorkingSample,
        edit: impl FnOnce(&mut Step) -> Result<()>,
    ) -> Result<()> {
        let mut step = self.step.clone();
        edit(&mut step)?;
        let (stats, spans) = sample.measure(&step)?;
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
                .ok_or_else(|| SplitterError::decision("only value proposals have this setting"))?;
            edit(extraction);
            Ok(())
        })
    }
}

#[derive(Debug, Clone)]
pub(crate) struct QueuedProposal {
    rank: usize,
    proposal: Proposal,
}

impl QueuedProposal {
    pub(crate) fn draft(&self, source: &str, missing_value: &str) -> ProposalDraft {
        ProposalDraft {
            step: self
                .proposal
                .candidate
                .provisional_step(source, missing_value),
            stats: self.proposal.stats.clone(),
            spans: self.proposal.spans.clone(),
            rank: self.rank,
            proposal: self.proposal.clone(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ProposalQueue {
    entries: Vec<QueuedProposal>,
}

impl ProposalQueue {
    pub(crate) fn arranged(ranked: Vec<Proposal>, skipped: &[ProposalId]) -> Self {
        let skip_position = |proposal: &Proposal| skipped.iter().position(|id| *id == proposal.id);
        let mut entries: Vec<QueuedProposal> = ranked
            .into_iter()
            .enumerate()
            .map(|(index, proposal)| QueuedProposal {
                rank: index + 1,
                proposal,
            })
            .collect();
        entries.sort_by_key(|entry| skip_position(&entry.proposal));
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
