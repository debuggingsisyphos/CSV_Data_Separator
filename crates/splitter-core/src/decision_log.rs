use crate::checklist::ColumnVerdict;
use crate::csv_source::CsvSource;
use crate::draft::QueuedProposal;
use crate::error::{Result, SplitterError};
use crate::identity::{ProposalId, RecipeId, SessionId, StepId, now_timestamp};
use crate::preparation::ChangeIndex;
use crate::project::{LogSettings, ValuePrivacy};
use crate::proposal::PatternStats;
use crate::reading::{ReadingChange, ReadingSettings};
use crate::recipe::ENGINE_VERSION;
use crate::session::SessionInput;
use crate::step::ProposalKind;
use crate::suggestion::{Answer, Suggestion};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const LOG_SCHEMA_VERSION: u32 = 5;

pub trait DecisionSink: Send {
    fn record(&mut self, record: &LogRecord) -> Result<()>;
}

pub struct DiscardingSink;

impl DecisionSink for DiscardingSink {
    fn record(&mut self, _record: &LogRecord) -> Result<()> {
        Ok(())
    }
}

pub struct JsonLinesFile {
    path: PathBuf,
    file: File,
}

impl JsonLinesFile {
    pub fn create(path: &Path) -> Result<Self> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)
                .map_err(|error| SplitterError::io(directory, error))?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|error| SplitterError::io(path, error))?;
        Ok(Self {
            path: path.to_path_buf(),
            file,
        })
    }
}

impl DecisionSink for JsonLinesFile {
    fn record(&mut self, record: &LogRecord) -> Result<()> {
        let mut line = serde_json::to_string(record).expect("a log record always serializes");
        line.push('\n');
        self.file
            .write_all(line.as_bytes())
            .map_err(|error| SplitterError::io(&self.path, error))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LogRecord {
    pub schema: u32,
    pub ts: String,
    pub session: SessionId,
    pub user: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe_id: Option<RecipeId>,
    #[serde(flatten)]
    pub event: LogEvent,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum LogEvent {
    SessionStart {
        input_file: String,
        sha256: String,
        rows: usize,
        column: String,
        engine_version: String,
    },
    ProposalShown {
        proposal: ProposalSnapshot,
    },
    Decision {
        decision: Decision,
        proposal: Option<ProposalSnapshot>,
        edited_pattern: Option<String>,
        step_id: Option<StepId>,
        column_name: Option<String>,
    },
    SessionEnd {
        decisions: usize,
        steps: usize,
        residual_share: f64,
    },
    ColumnChecked {
        input_file: String,
        sha256: String,
        column: String,
        outcome: Option<ColumnVerdict>,
    },
    FileAccepted {
        input_file: String,
        sha256: String,
        rows: usize,
        output: Option<String>,
    },
    ReadingConfirmed {
        input_file: String,
        sha256: String,
        reading: ReadingSettings,
        /// For each preparation rule, in order, how many cells of each column it changed.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        cells_changed: Vec<BTreeMap<String, usize>>,
        /// Columns that lost their verdict because the reading changed their values or no
        /// longer reads them.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        to_check_again: Vec<String>,
    },
    SuggestionAnswered {
        input_file: String,
        sha256: String,
        column: String,
        rule: String,
        answer: Answer,
        pre_set: bool,
        rows: usize,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        examples: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Accept,
    Ignore,
    HardDecline,
    SoftDecline,
    Skip,
    Manual,
    EditStep,
    NameResidual,
    SearchIn,
    StopSearching,
    RemoveStep,
    Undo,
}

#[derive(Debug, Clone, Default)]
pub struct DecisionDetails {
    pub edited_pattern: Option<String>,
    pub step_id: Option<StepId>,
    pub column_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProposalSnapshot {
    pub id: ProposalId,
    pub kind: ProposalKind,
    pub proposer: String,
    pub source: String,
    pub pattern: String,
    pub display: String,
    pub rank: usize,
    pub score: f64,
    pub alternatives: usize,
    pub stats: StatsSnapshot,
}

impl ProposalSnapshot {
    fn of(queued: &QueuedProposal, privacy: ValuePrivacy) -> Self {
        let proposal = queued.proposal();
        Self {
            id: proposal.id.clone(),
            kind: proposal.candidate.kind,
            proposer: proposal.candidate.proposer.to_string(),
            source: proposal.source.clone(),
            pattern: proposal.candidate.rule.describe(),
            display: proposal.candidate.display.clone(),
            rank: queued.rank(),
            score: proposal.score,
            alternatives: proposal.alternatives.len(),
            stats: StatsSnapshot::of(&proposal.stats, privacy),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StatsSnapshot {
    pub coverage: f64,
    pub uniqueness: f64,
    pub distinct: usize,
    pub matched_rows: usize,
    pub ambiguous_rows: usize,
    pub out_of_range_rows: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_values: Option<Vec<LoggedValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examples: Option<Vec<String>>,
}

impl StatsSnapshot {
    fn of(stats: &PatternStats, privacy: ValuePrivacy) -> Self {
        Self {
            coverage: stats.coverage,
            uniqueness: stats.uniqueness,
            distinct: stats.distinct_values,
            matched_rows: stats.matched_rows,
            ambiguous_rows: stats.ambiguous_rows,
            out_of_range_rows: stats.out_of_range_rows,
            top_values: stats
                .top_values
                .iter()
                .map(|count| {
                    privacy.protect(&count.value).map(|value| LoggedValue {
                        value,
                        rows: count.rows,
                    })
                })
                .collect(),
            examples: stats
                .examples
                .iter()
                .map(|example| privacy.protect(&example.cell))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct LoggedValue {
    pub value: String,
    pub rows: usize,
}

pub struct DecisionLog {
    sink: Box<dyn DecisionSink>,
    session: SessionId,
    user: String,
    recipe_id: Option<RecipeId>,
    privacy: ValuePrivacy,
    path: Option<PathBuf>,
}

impl DecisionLog {
    const FILE_EXTENSION: &'static str = "jsonl";

    pub fn new(sink: Box<dyn DecisionSink>, settings: &LogSettings, recipe_id: &RecipeId) -> Self {
        Self::for_recipe(sink, settings, Some(recipe_id.clone()))
    }

    fn for_recipe(
        sink: Box<dyn DecisionSink>,
        settings: &LogSettings,
        recipe_id: Option<RecipeId>,
    ) -> Self {
        Self {
            sink,
            session: SessionId::generate(),
            user: settings.resolved_user(),
            recipe_id,
            privacy: settings.values,
            path: None,
        }
    }

    pub fn discarding(settings: &LogSettings, recipe_id: &RecipeId) -> Self {
        Self::new(Box::new(DiscardingSink), settings, recipe_id)
    }

    pub fn discarding_checks(settings: &LogSettings) -> Self {
        Self::for_recipe(Box::new(DiscardingSink), settings, None)
    }

    pub fn in_directory(
        directory: &Path,
        settings: &LogSettings,
        recipe_id: &RecipeId,
    ) -> Result<Self> {
        Self::opened_in(directory, settings, Some(recipe_id.clone()))
    }

    /// A log for checking the columns of files, outside any recipe.
    pub fn of_checks(directory: &Path, settings: &LogSettings) -> Result<Self> {
        Self::opened_in(directory, settings, None)
    }

    fn opened_in(
        directory: &Path,
        settings: &LogSettings,
        recipe_id: Option<RecipeId>,
    ) -> Result<Self> {
        let mut log = Self::for_recipe(Box::new(DiscardingSink), settings, recipe_id);
        if settings.enabled {
            let path = directory.join(log.file_name());
            log.sink = Box::new(JsonLinesFile::create(&path)?);
            log.path = Some(path);
        }
        Ok(log)
    }

    fn file_name(&self) -> String {
        let file_safe_time = now_timestamp().replace(':', "-");
        let file_safe_user: String = self
            .user
            .chars()
            .map(|character| {
                if character.is_alphanumeric() {
                    character
                } else {
                    '_'
                }
            })
            .collect();
        format!(
            "{file_safe_time}_{file_safe_user}_{}.{}",
            self.session,
            Self::FILE_EXTENSION
        )
    }

    pub fn user(&self) -> &str {
        &self.user
    }

    pub fn session(&self) -> &SessionId {
        &self.session
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn session_started(&mut self, input: &SessionInput, column: &str) -> Result<()> {
        self.record(LogEvent::SessionStart {
            input_file: input.file_name.clone(),
            sha256: input.sha256.to_string(),
            rows: input.rows,
            column: column.to_string(),
            engine_version: ENGINE_VERSION.to_string(),
        })
    }

    pub fn proposal_shown(&mut self, queued: &QueuedProposal) -> Result<()> {
        let proposal = ProposalSnapshot::of(queued, self.privacy);
        self.record(LogEvent::ProposalShown { proposal })
    }

    pub fn decided(
        &mut self,
        decision: Decision,
        proposal: Option<&QueuedProposal>,
        details: DecisionDetails,
    ) -> Result<()> {
        self.record(LogEvent::Decision {
            decision,
            proposal: proposal.map(|queued| ProposalSnapshot::of(queued, self.privacy)),
            edited_pattern: details.edited_pattern,
            step_id: details.step_id,
            column_name: details.column_name,
        })
    }

    pub fn session_ended(
        &mut self,
        decisions: usize,
        steps: usize,
        residual_share: f64,
    ) -> Result<()> {
        self.record(LogEvent::SessionEnd {
            decisions,
            steps,
            residual_share,
        })
    }

    pub fn column_checked(
        &mut self,
        input: &SessionInput,
        column: &str,
        verdict: Option<&ColumnVerdict>,
    ) -> Result<()> {
        self.record(LogEvent::ColumnChecked {
            input_file: input.file_name.clone(),
            sha256: input.sha256.to_string(),
            column: column.to_string(),
            outcome: verdict.cloned(),
        })
    }

    pub fn file_accepted(&mut self, input: &SessionInput, output: Option<&str>) -> Result<()> {
        self.record(LogEvent::FileAccepted {
            input_file: input.file_name.clone(),
            sha256: input.sha256.to_string(),
            rows: input.rows,
            output: output.map(str::to_string),
        })
    }

    /// How a file is to be read, as the analyst set it; only what differs from the default reading
    /// is written.
    pub fn reading_confirmed(
        &mut self,
        source: &CsvSource,
        changes: &ChangeIndex,
        change: &ReadingChange,
    ) -> Result<()> {
        self.record(LogEvent::ReadingConfirmed {
            input_file: source.file_name().to_string(),
            sha256: source.fingerprint().to_string(),
            reading: source.reading().clone(),
            cells_changed: (0..changes.rules())
                .map(|rule| changes.counts_by_column(rule))
                .collect(),
            to_check_again: change.touched().cloned().collect(),
        })
    }

    /// How the analyst answered a column check's suggestion, logged when the column is decided;
    /// example values follow the privacy setting.
    pub fn suggestion_answered(
        &mut self,
        input: &SessionInput,
        column: &str,
        suggestion: &Suggestion,
    ) -> Result<()> {
        let examples = suggestion
            .examples
            .iter()
            .filter_map(|value| self.privacy.protect(value))
            .collect();
        self.record(LogEvent::SuggestionAnswered {
            input_file: input.file_name.clone(),
            sha256: input.sha256.to_string(),
            column: column.to_string(),
            rule: suggestion.rule.name().to_string(),
            answer: suggestion.answer,
            pre_set: suggestion.keeps_proposed_answer(),
            rows: suggestion.rows.len(),
            examples,
        })
    }

    fn record(&mut self, event: LogEvent) -> Result<()> {
        let record = LogRecord {
            schema: LOG_SCHEMA_VERSION,
            ts: now_timestamp(),
            session: self.session.clone(),
            user: self.user.clone(),
            recipe_id: self.recipe_id.clone(),
            event,
        };
        self.sink.record(&record)
    }
}
