pub mod apply;
pub mod checklist;
pub mod csv_source;
pub mod decision_log;
pub mod draft;
pub mod error;
pub mod evaluation;
pub mod folder;
pub mod identity;
pub mod normalize;
pub mod preparation;
pub mod problem;
pub mod profile;
pub mod project;
pub mod proposal;
pub mod proposers;
pub mod reading;
pub mod reading_findings;
pub mod reading_preview;
pub mod recipe;
pub mod replacing_file;
mod row_order;
mod row_reading;
pub mod rule;
pub mod session;
pub mod shape;
mod source_rows;
pub mod spelling;
pub mod split;
pub mod step;
mod step_links;
pub mod suggestion;
pub mod text;
pub mod warning;
pub mod whole_column;
pub mod working_sample;
pub mod workspace;

pub use apply::{
    ApplyJob, ApplyOptions, ApplyReport, PlanReport, REPORT_VERSION, ReadingReport, RuleReport,
    StatusTally, StepReport,
};
pub use checklist::{AcceptedFile, Checklist, ColumnVerdict, FileChecklist};
pub use csv_source::{
    ColumnFill, ColumnSample, CsvDialect, CsvSource, DelimiterOrigin, ExampleRows, NotText,
    RaggedRows, RecordWidth, SourceProfile, SourceRecord, TextEncoding,
};
pub use decision_log::{
    Decision, DecisionDetails, DecisionLog, DecisionSink, DiscardingSink, JsonLinesFile, LogEvent,
    LogRecord,
};
pub use draft::{
    CorrectionEntry, DraftOrigin, PatternEdit, QueuedProposal, RuleDraft, VocabularyEntry,
};
pub use error::{Result, SplitterError};
pub use evaluation::{ColumnAccuracy, EvaluationReport, GoldRow, GoldStandard, Mismatch};
pub use folder::{
    ColumnToReview, CsvFolder, FileCheck, FilePlan, FileState, FolderFile, FolderSummary,
};
pub use identity::{ContentHash, ProposalId, RecipeId, SessionId, StepId};
pub use normalize::{HiddenCharacter, MapLookup, NormalizeOp, UnmappedPolicy};
pub use preparation::{CellPosition, ChangeIndex, ColumnScope, Preparation, PreparationRule};
pub use problem::{Fix, Location, Problem, ProblemKind, ProblemReport, TextPosition};
pub use profile::{
    Amount, AmountBin, AmountFilter, AmountRange, AmountSummary, CharacterChecks, CharacterIssue,
    ColumnProfile, DecimalMark, FrequentValues, LengthBin, LengthTally, Part, PartCount, PartKind,
    PartTally, PositionBlock, PositionStrip, ProfileView, Quartiles, RowFilter, ShapeCount,
    ShapeTally, SpellingGroup, SpellingGroups, SpellingVariant,
};
pub use project::{
    ApplySettings, Locale, LogSettings, Project, ProjectConfig, ProposalSettings, ValuePrivacy,
};
pub use proposal::{
    AnalyzedSample, Candidate, Correction, Example, PatternStats, Proposal, ProposalEngine, Ranker,
    SharedClaim, ValueCount,
};
pub use proposers::{ProposalContext, Proposer};
pub use reading::{ColumnFingerprints, Delimiter, ReadingChange, ReadingSettings, RowNumber};
pub use reading_findings::{
    CharacterCount, CharacterInventory, FindingKind, ReadingFinding, Remedy,
};
pub use reading_preview::{PreviewCell, ReadingPreview, RowRole};
pub use recipe::{DeclinedProposal, InputSettings, OutputSettings, Placement, Recipe};
pub use replacing_file::ReplacingFile;
pub use row_order::{RowOrder, SortDirection};
pub use rule::{RuleDefinition, RuleMatch};
pub use session::{ReviewSession, SessionDecline, SessionInput, SourceFill, SplitProgress};
pub use source_rows::ResidualSummary;
pub use spelling::{Speller, TypoTolerance};
pub use split::{CompiledRecipe, FieldOutcome, FieldStatus, Residual, SharedClaims, SplitRow};
pub use step::{
    CreationStats, FlagExtraction, NoiseRemoval, OnMultiple, Origin, ProposalKind, Provenance,
    Step, StepKind, ValueExtraction, ValueRange,
};
pub use suggestion::{
    Answer, ColumnCheck, ColumnSuffixes, FileColumns, Finding, RowContext, Rule, SuggestedAction,
    SuggestedStep, Suggestion, Suggestions,
};
pub use text::{Span, TextSignature, Token, Tokenizer};
pub use warning::Warning;
pub use whole_column::{RuleOutcomes, TableColumn, ValueRows, WholeColumn};
pub use working_sample::{
    ColumnChange, ExtractedColumn, Preview, PreviewRow, PreviewRows, ResidualHint, WorkingSample,
};
pub use workspace::{ColumnProgress, ReadingDoubt, RecipeShelf, StoredRecipe, Workspace};

pub(crate) fn share(part: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        part as f64 / total as f64
    }
}
