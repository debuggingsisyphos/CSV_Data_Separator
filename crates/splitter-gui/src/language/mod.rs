mod column_check;
mod english;
mod german;
mod links;
mod reading;
mod regex;

pub use column_check::{ColumnCheckTexts, Layer, Template};
pub use links::LinkTexts;
pub use reading::{ReadingTexts, columns_listed, is_unseen, visible};
pub use regex::RegexTexts;

use splitter_core::{
    FieldStatus, Fix, Location, NormalizeOp, OnMultiple, Origin, Problem, ProblemKind,
    ProposalKind, StepKind, Warning,
};
use std::str::FromStr;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const WINDOW_TITLE: &str = "splitter";
pub const APP_NAME: &str = "splitter";
pub const DISMISS: &str = "×";

/// A language the interface can be shown in. Adding one: a file with its `Texts`, a variant here,
/// and its entries in the matches below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    German,
}

static CURRENT_LANGUAGE: AtomicUsize = AtomicUsize::new(0);

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::German];
    pub const FALLBACK: Self = Self::English;

    pub fn texts(self) -> &'static Texts {
        match self {
            Self::English => &english::ENGLISH,
            Self::German => &german::GERMAN,
        }
    }

    /// The ISO 639-1 code, as settings and the command line name the language.
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::German => "de",
        }
    }

    /// The language's name in itself, as the picker lists it.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::German => "Deutsch",
        }
    }

    pub fn current() -> Self {
        Self::ALL[CURRENT_LANGUAGE.load(Ordering::Relaxed)]
    }

    pub fn select(self) {
        let index = Self::ALL
            .iter()
            .position(|language| *language == self)
            .expect("every language is listed in ALL");
        CURRENT_LANGUAGE.store(index, Ordering::Relaxed);
    }

    /// The computer's language, if the interface has it.
    pub fn of_system() -> Option<Self> {
        sys_locale::get_locale()?.parse().ok()
    }
}

/// Reads a language code such as `de`, `de-DE` or `de_DE.UTF-8`.
impl FromStr for Language {
    type Err = String;

    fn from_str(code: &str) -> Result<Self, Self::Err> {
        let primary = code
            .split(['-', '_', '.'])
            .next()
            .unwrap_or_default()
            .to_lowercase();
        Self::ALL
            .into_iter()
            .find(|language| language.code() == primary)
            .ok_or_else(|| format!("{} {code}", texts().unknown_language))
    }
}

/// The texts of the language the interface is shown in.
pub fn texts() -> &'static Texts {
    Language::current().texts()
}

/// A noun as it is counted: "1 row", "3 rows".
pub struct Counted {
    pub one: &'static str,
    pub many: &'static str,
}

impl Counted {
    const SINGLE: usize = 1;

    pub fn of(&self, count: usize) -> String {
        let noun = if count == Self::SINGLE {
            self.one
        } else {
            self.many
        };
        format!("{} {noun}", texts().number(count))
    }

    /// The count with its phrase, whose gaps are filled as a template's are.
    pub fn fill(&self, count: usize, values: &[&dyn std::fmt::Display]) -> String {
        Template::gaps_filled(&self.of(count), values)
    }
}

/// Everything the interface says, in one language.
pub struct Texts {
    pub decimal_separator: char,
    pub thousands_separator: char,
    pub language: &'static str,
    pub appearance: &'static str,
    pub appearance_system: &'static str,
    pub appearance_light: &'static str,
    pub appearance_dark: &'static str,
    pub help_language: &'static str,
    pub unknown_language: &'static str,
    pub no_settings_folder: &'static str,
    pub dialog_open: &'static str,
    pub dialog_unavailable: &'static str,
    pub dialog_unavailable_fix: &'static str,

    pub status_matched: &'static str,
    pub status_not_mentioned: &'static str,
    pub status_ambiguous: &'static str,
    pub status_out_of_range: &'static str,
    pub status_unrecognized: &'static str,
    pub status_unmapped: &'static str,
    pub status_corrected: &'static str,
    pub status_source_empty: &'static str,
    pub corrected_hint: &'static str,
    pub corrections: &'static str,
    pub corrections_hint: &'static str,
    pub read_as: &'static str,
    pub rows_corrected: &'static str,
    pub kind_value: &'static str,
    pub kind_category: &'static str,
    pub kind_flag: &'static str,
    pub multiple_leave_empty: &'static str,
    pub multiple_first: &'static str,
    pub multiple_last: &'static str,
    pub multiple_join: &'static str,

    pub tagline: &'static str,
    pub browse: &'static str,
    pub csv_files: &'static str,
    pub recipe_files: &'static str,

    pub delimiter: &'static str,
    pub rows: Counted,
    pub left_out_columns: Counted,
    pub rows_above_header: Counted,
    pub empty_rows_left_out: Counted,
    pub rows_with_extra_fields_left_out: Counted,
    pub preparation_rules: Counted,
    pub columns_to_check_again: Template,
    pub project: &'static str,
    pub no_project_hint: &'static str,
    pub create_project: &'static str,
    pub create_project_hint: &'static str,
    pub recipe: &'static str,
    pub new_recipe: &'static str,
    pub resumes_recipe: &'static str,
    pub steps: Counted,
    pub column: &'static str,
    pub lowercase_column: &'static str,
    pub choose_column: &'static str,
    pub key_column: &'static str,
    pub key_column_hint: &'static str,
    pub no_key_column: &'static str,

    pub recipe_file: &'static str,
    pub without_decision_log: &'static str,
    pub no_decision_log: &'static str,
    pub undo: &'static str,
    pub undo_hint: &'static str,
    pub manual_rule: &'static str,
    pub manual_rule_hint: &'static str,
    pub apply_hint: &'static str,
    pub column_done: &'static str,
    pub column_done_last: &'static str,
    pub column_done_last_hint: &'static str,
    pub open_proposals: Counted,
    pub nothing_open: &'static str,
    pub column_done_hint: &'static str,
    pub back_to_columns: &'static str,
    pub back_to_columns_hint: &'static str,

    pub checks_not_saved: &'static str,
    pub rows_with_extra_fields: Counted,
    pub extra_fields_hint: &'static str,
    pub rows_with_missing_fields: Counted,
    pub missing_fields_hint: &'static str,
    pub of: &'static str,
    pub columns_checked: &'static str,
    pub to_check: &'static str,
    pub nothing_to_check: &'static str,
    pub look_fine: &'static str,
    pub looks_fine: &'static str,
    pub keep_all: &'static str,
    pub keep_all_hint: &'static str,
    pub in_progress: &'static str,
    pub split_state: &'static str,
    pub kept: &'static str,
    pub split_with: &'static str,
    pub kept_as_it_is: &'static str,
    pub columns_kept_as_they_are: Counted,
    pub unknown_column: &'static str,
    pub all_columns_checked: &'static str,
    pub all_columns_checked_hint: &'static str,
    pub choose_column_left: &'static str,
    pub choose_file_left: &'static str,
    pub other_file_or_folder: &'static str,
    pub other_file_or_folder_hint: &'static str,
    pub next_column: &'static str,
    pub next_column_hint: &'static str,
    pub split_hint: &'static str,
    pub review_again: &'static str,
    pub review_again_hint: &'static str,
    pub tick_hint: &'static str,
    pub reopen: &'static str,
    pub reopen_hint: &'static str,
    pub path_placeholder: &'static str,
    pub path_ways: &'static str,
    pub path_is_file: &'static str,
    pub path_is_folder: &'static str,
    pub path_missing: &'static str,
    pub choose_file: &'static str,
    pub choose_file_hint: &'static str,
    pub choose_folder: &'static str,
    pub choose_folder_hint: &'static str,
    pub open_path: &'static str,
    pub then_columns: &'static str,
    pub recipe_saved: &'static str,
    pub decisions: Counted,
    pub decision_log: &'static str,

    pub no_steps: &'static str,
    pub noise: &'static str,
    pub residual: &'static str,
    pub of_rows: &'static str,
    pub if_accepted: &'static str,
    pub leftovers: &'static str,
    pub for_example: &'static str,
    pub residual_column: &'static str,
    pub residual_column_hint: &'static str,
    pub rename: &'static str,
    pub preview: &'static str,
    pub preview_hint: &'static str,

    pub column_name: &'static str,
    pub column_name_hint: &'static str,
    pub accept: &'static str,
    pub accept_hint: &'static str,
    pub accept_flag: &'static str,
    pub accept_flag_hint: &'static str,
    pub remove_noise: &'static str,
    pub remove_noise_hint: &'static str,
    pub close_rule: &'static str,
    pub close_rule_hint: &'static str,
    pub rule_type_hint: &'static str,
    pub accept_needs_name: &'static str,
    pub ignore: &'static str,
    pub ignore_hint: &'static str,
    pub hard_decline: &'static str,
    pub hard_decline_ask: &'static str,
    pub confirm_hard_decline: &'static str,
    pub cancel: &'static str,
    pub hard_decline_hint: &'static str,
    pub soft_decline: &'static str,
    pub soft_decline_hint: &'static str,
    pub skip: &'static str,
    pub skip_hint: &'static str,

    pub no_more_proposals: &'static str,
    pub no_more_proposals_hint: &'static str,
    pub proposal: &'static str,
    pub own_rule: &'static str,
    pub changing_step: &'static str,
    pub no_pattern_yet: &'static str,
    pub open: &'static str,
    pub proposed_by: &'static str,
    pub edited: &'static str,
    pub edited_hint: &'static str,
    pub coverage: &'static str,
    pub coverage_hint: &'static str,
    pub unique: &'static str,
    pub unique_hint: &'static str,
    pub ambiguous_hint: &'static str,
    pub distinct: Counted,
    pub refine: &'static str,
    pub advanced_regex: &'static str,
    pub enter_regex: &'static str,
    pub use_regex: &'static str,
    pub typos_not_corrected: &'static str,
    pub typos_not_corrected_hint: &'static str,
    pub reset_text: &'static str,
    pub unless: &'static str,
    pub unless_hint: &'static str,
    pub unless_placeholder: &'static str,
    pub set: &'static str,
    pub discard_edits: &'static str,
    pub discard_edits_hint: &'static str,
    pub range: &'static str,
    pub range_hint: &'static str,
    pub suggest: &'static str,
    pub remove: &'static str,
    pub on_multiple: &'static str,
    pub on_multiple_hint: &'static str,
    pub missing_value: &'static str,
    pub missing_value_hint: &'static str,
    pub vocabulary: &'static str,
    pub vocabulary_hint: &'static str,
    pub no_match: &'static str,
    pub alternatives: &'static str,
    pub next_alternative: &'static str,
    pub original: &'static str,
    pub original_hint: &'static str,
    pub sort_hint: &'static str,
    pub proposed: &'static str,
    pub proposed_column_hint: &'static str,

    pub step_kind: &'static str,

    pub apply_title: &'static str,
    pub apply_intro: &'static str,
    pub file_output_title: &'static str,
    pub left_out: &'static str,
    pub write_output: &'static str,
    pub write_output_hint: &'static str,
    pub nothing_split_yet: &'static str,
    pub output_file: &'static str,
    pub status_column: &'static str,
    pub status_column_hint: &'static str,
    pub byte_order_mark: &'static str,
    pub writing_output: &'static str,
    pub byte_order_mark_hint: &'static str,
    pub run_apply: &'static str,
    pub report: &'static str,
    pub needs_attention: &'static str,
    pub written_to: &'static str,
    pub residual_rows: &'static str,

    pub test_title: &'static str,
    pub test_intro: &'static str,
    pub gold_file: &'static str,
    pub min_row_accuracy: &'static str,
    pub run_test: &'static str,
    pub not_produced: &'static str,
    pub row_accuracy: &'static str,
    pub minimum: &'static str,
    pub passed: &'static str,
    pub failed: &'static str,
    pub mismatches: &'static str,
    pub line: &'static str,
    pub expected: &'static str,
    pub actual: &'static str,

    pub review_tab: &'static str,
    pub review_tab_hint: &'static str,
    pub test_tab: &'static str,
    pub apply_tab: &'static str,

    pub progress: &'static str,
    pub in_columns: &'static str,
    pub progress_hint: &'static str,
    pub to_do: &'static str,
    pub weaker_suggestions: Counted,
    pub new: &'static str,
    pub new_hint: &'static str,
    pub name_leftover_task: &'static str,
    pub done: &'static str,
    pub step_details_hint: &'static str,
    pub remove_step: &'static str,
    pub edit_step: &'static str,
    pub edit_step_hint: &'static str,
    pub remove_step_hint: &'static str,
    pub never: &'static str,
    pub not_now: &'static str,
    pub value_step: &'static str,
    pub flag_step: &'static str,
    pub noise_step: &'static str,

    pub every_row: &'static str,
    pub rows_without_match: &'static str,
    pub rows_needing_attention: &'static str,
    pub no_rows_selected: &'static str,
    pub counting_whole_column: &'static str,
    pub rule_values: &'static str,
    pub rule_values_hint: &'static str,
    pub no_rule_values: &'static str,

    pub added_column: &'static str,
    pub changed_step: &'static str,
    pub ignored_as_noise: &'static str,
    pub declined_for_now: &'static str,
    pub declined_for_good: &'static str,
    pub residual_renamed: &'static str,
    pub removed_step: &'static str,
    pub undone: &'static str,

    pub csv_step: &'static str,
    pub choose_recipe: &'static str,
    pub unreadable: &'static str,
    pub change_recipe: &'static str,
    pub change_recipe_hint: &'static str,
    pub open_recipe: &'static str,
    pub open_recipe_hint: &'static str,
    pub new_recipe_as: &'static str,
    pub new_recipe_as_hint: &'static str,

    pub about: &'static str,
    pub help_csv: &'static str,
    pub help_column: &'static str,
    pub help_recipe_path: &'static str,
    pub help_recipe_name: &'static str,

    pub new_here: &'static str,
    pub try_practice: &'static str,
    pub try_practice_hint: &'static str,
    pub practice: &'static str,
    pub practice_done: &'static str,
    pub practice_ended: &'static str,
    pub end_practice: &'static str,
    pub end_practice_hint: &'static str,
    pub skip_lesson: &'static str,
    pub lesson_accept: &'static str,
    pub lesson_rename: &'static str,
    pub lesson_filter: &'static str,
    pub lesson_decline: &'static str,
    pub lesson_undo: &'static str,
    pub lesson_inspect: &'static str,
    pub lesson_test: &'static str,

    pub same_columns_as: &'static str,
    pub taken_over_clean: &'static str,
    pub taken_over_to_review: &'static str,
    pub warning_drift: Template,
    pub warning_status: Template,
    pub warning_duplicate_keys: Template,
    pub duplicate_values: Counted,
    pub warning_dialect: Template,
    pub warning_extra_fields: Counted,
    pub warning_overlapping_claims: Template,
    pub warning_unexpected_shapes: Template,
    pub warning_missing_preparation: Template,
    pub shared_claim: Template,
    pub shared_claim_hint: &'static str,
    pub check_every_column_first: &'static str,
    pub accept_file: &'static str,
    pub accept_and_next: &'static str,
    pub accept_file_hint: &'static str,
    pub file_accepted_written: &'static str,
    pub file_accepted_nothing_written: &'static str,
    pub next_file: &'static str,
    pub back_to_folder: &'static str,
    pub counted_files: Counted,

    pub file_new: &'static str,
    pub file_accepted: &'static str,
    pub accepted_files: &'static str,
    pub file_changed: &'static str,
    pub file_changed_hint: &'static str,
    pub go_to_columns: &'static str,
    pub look_again_file: &'static str,
    pub counted_csv_files: Counted,
    pub files_accepted: &'static str,
    pub no_file_left: &'static str,
    pub no_csv_files: &'static str,
    pub columns_prefix: &'static str,
    pub folder_needs_project: &'static str,
    pub folder_needs_project_hint: &'static str,
    pub create_project_here: &'static str,
    pub all_files_accepted: &'static str,
    pub files: &'static str,
    pub rows_written: &'static str,
    pub kept_columns: &'static str,
    pub split_columns: &'static str,
    pub column_needs_file: &'static str,
    pub show_rows: &'static str,
    pub show_rows_hint: &'static str,
    pub crash_title: &'static str,
    pub crash_explanation: &'static str,
    pub crash_report_written: &'static str,
    pub quit: &'static str,
    pub back_to_start: &'static str,
    pub problems: ProblemTexts,
    pub regex: RegexTexts,
    pub links: LinkTexts,
    pub reading: ReadingTexts,
    pub column_check: ColumnCheckTexts,
}

/// The problems of the core in the interface's words: summaries by kind, advice by fix.
pub struct ProblemTexts {
    pub what_to_do: &'static str,
    pub retry_button: &'static str,
    pub other_file_button: &'static str,
    pub read_repaired_button: &'static str,
    pub read_from_header_row_button: Template,
    pub details: &'static str,
    pub error_code: &'static str,
    pub copy_details: &'static str,
    pub copy_details_hint: &'static str,
    pub input_line: &'static str,
    pub column: &'static str,
    pub pattern: &'static str,
    pub file_not_found: &'static str,
    pub file_in_use: &'static str,
    pub no_permission: &'static str,
    pub file_access: &'static str,
    pub csv_malformed: &'static str,
    pub file_syntax: &'static str,
    pub no_header: &'static str,
    pub title_above_header: &'static str,
    pub duplicate_header: &'static str,
    pub unnamed_columns: &'static str,
    pub unknown_column: &'static str,
    pub invalid_regex: &'static str,
    pub invalid_recipe: &'static str,
    pub newer_format: &'static str,
    pub no_project: &'static str,
    pub not_allowed: &'static str,
    pub garbled_text: &'static str,
    pub output_is_input: &'static str,
    pub workbook: &'static str,
    pub not_text: &'static str,
    pub check_path: &'static str,
    pub close_other_program: &'static str,
    pub retry: &'static str,
    pub choose_other_file: &'static str,
    pub check_permissions: &'static str,
    pub check_csv_line: &'static str,
    pub correct_file: &'static str,
    pub add_header: &'static str,
    pub rename_headers: &'static str,
    pub choose_column: &'static str,
    pub correct_regex: &'static str,
    pub correct_recipe: &'static str,
    pub update_splitter: &'static str,
    pub create_project: &'static str,
    pub read_repaired: &'static str,
    pub choose_other_output: &'static str,
    pub save_as_csv: &'static str,
    pub read_from_header_row: Template,
}

impl ProblemTexts {
    pub fn summary(&self, kind: ProblemKind) -> &'static str {
        match kind {
            ProblemKind::FileNotFound => self.file_not_found,
            ProblemKind::FileInUse => self.file_in_use,
            ProblemKind::NoPermission => self.no_permission,
            ProblemKind::FileAccess => self.file_access,
            ProblemKind::CsvMalformed => self.csv_malformed,
            ProblemKind::FileSyntax => self.file_syntax,
            ProblemKind::NoHeader => self.no_header,
            ProblemKind::TitleAboveHeader => self.title_above_header,
            ProblemKind::DuplicateHeader => self.duplicate_header,
            ProblemKind::UnnamedColumns => self.unnamed_columns,
            ProblemKind::UnknownColumn => self.unknown_column,
            ProblemKind::InvalidRegex => self.invalid_regex,
            ProblemKind::InvalidRecipe => self.invalid_recipe,
            ProblemKind::NewerFormat => self.newer_format,
            ProblemKind::NoProject => self.no_project,
            ProblemKind::NotAllowed => self.not_allowed,
            ProblemKind::GarbledText => self.garbled_text,
            ProblemKind::OutputIsInput => self.output_is_input,
            ProblemKind::Workbook => self.workbook,
            ProblemKind::NotText => self.not_text,
        }
    }

    pub fn advice(&self, fix: Fix) -> String {
        let advice = match fix {
            Fix::CheckPath => self.check_path,
            Fix::CloseOtherProgram => self.close_other_program,
            Fix::Retry => self.retry,
            Fix::ChooseOtherFile => self.choose_other_file,
            Fix::CheckPermissions => self.check_permissions,
            Fix::CheckCsvLine => self.check_csv_line,
            Fix::CorrectFile => self.correct_file,
            Fix::AddHeader => self.add_header,
            Fix::RenameHeaders => self.rename_headers,
            Fix::ChooseColumn => self.choose_column,
            Fix::CorrectRegex => self.correct_regex,
            Fix::CorrectRecipe => self.correct_recipe,
            Fix::UpdateSplitter => self.update_splitter,
            Fix::CreateProject => self.create_project,
            Fix::ReadRepaired => self.read_repaired,
            Fix::ChooseOtherOutput => self.choose_other_output,
            Fix::SaveAsCsv => self.save_as_csv,
            Fix::ReadFromHeaderRow(row) => return self.read_from_header_row.fill(&[&row]),
        };
        advice.to_string()
    }

    /// The label of a fix that is a button on the problem's card.
    pub fn button(&self, fix: Fix) -> String {
        match fix {
            Fix::Retry => self.retry_button.to_string(),
            Fix::ChooseOtherFile => self.other_file_button.to_string(),
            Fix::ReadRepaired => self.read_repaired_button.to_string(),
            Fix::ReadFromHeaderRow(row) => self.read_from_header_row_button.fill(&[&row]),
            other => self.advice(other),
        }
    }

    /// The problem in one line: what happened, where and why.
    pub fn describe(&self, problem: &Problem) -> String {
        let mut line = self.summary(problem.kind).to_string();
        if let Some(location) = &problem.location {
            line.push_str(&format!(" ({})", self.location(location)));
        }
        if let Some(cause) = &problem.cause {
            line.push_str(&format!(": {cause}"));
        }
        line
    }

    pub fn location(&self, location: &Location) -> String {
        match location {
            Location::File { .. } => location.to_string(),
            Location::InputLine(line) => format!("{} {line}", self.input_line),
            Location::Column(column) => format!("{} '{column}'", self.column),
            Location::Pattern(pattern) => format!("{} '{pattern}'", self.pattern),
        }
    }
}

impl Texts {
    pub const ONE_PLACE: usize = 1;
    const RULE_SEPARATOR: &'static str = "; ";
    const PERCENT: f64 = 100.0;

    /// Preparation rules as a list; each is worded as in the rule list of step 1.
    pub fn rules_listed(&self, rules: &[NormalizeOp]) -> String {
        let named: Vec<String> = rules.iter().map(|op| self.reading.operation(op)).collect();
        named.join(Self::RULE_SEPARATOR)
    }

    pub fn percent(&self, share: f64) -> String {
        format!("{} %", self.decimal(share * Self::PERCENT, Self::ONE_PLACE))
    }

    /// The core's names for these stay English in files; the interface shows them in its language.
    pub fn warning(&self, warning: &Warning) -> String {
        match warning {
            Warning::Drift {
                column,
                coverage_at_creation,
                coverage,
            } => self.warning_drift.fill(&[
                column,
                &self.percent(*coverage_at_creation),
                &self.percent(*coverage),
            ]),
            Warning::StatusNeedsAttention {
                column,
                status,
                rows,
            } => self.warning_status.fill(&[
                column,
                &self.rows.of(*rows),
                &self.field_status(*status),
            ]),
            Warning::DuplicateKeys { rows } => self
                .warning_duplicate_keys
                .fill(&[&self.duplicate_values.of(*rows)]),
            Warning::DialectMismatch {
                recipe_delimiter,
                recipe_encoding,
                file_delimiter,
                file_encoding,
            } => self.warning_dialect.fill(&[
                &file_delimiter.escape_default(),
                &file_encoding.label(),
                &recipe_delimiter.escape_default(),
                &recipe_encoding.label(),
            ]),
            Warning::ExtraFields { rows, examples } => self
                .warning_extra_fields
                .fill(*rows, &[&examples.join(", ")]),
            Warning::OverlappingClaims {
                first_column,
                second_column,
                rows,
                examples,
            } => self.warning_overlapping_claims.fill(&[
                first_column,
                second_column,
                &self.rows.of(*rows),
                &examples.join(", "),
            ]),
            Warning::MissingPreparation { column, rules } => self
                .warning_missing_preparation
                .fill(&[column, &self.rules_listed(rules)]),
            Warning::UnexpectedShapes {
                column,
                shapes,
                rows,
            } => self.warning_unexpected_shapes.fill(&[
                column,
                &self.rows.of(*rows),
                &shapes.join(", "),
            ]),
        }
    }

    pub fn field_status(&self, status: FieldStatus) -> &'static str {
        match status {
            FieldStatus::Matched => self.status_matched,
            FieldStatus::NotMentioned => self.status_not_mentioned,
            FieldStatus::Ambiguous => self.status_ambiguous,
            FieldStatus::OutOfRange => self.status_out_of_range,
            FieldStatus::Unrecognized => self.status_unrecognized,
            FieldStatus::Unmapped => self.status_unmapped,
            FieldStatus::Corrected => self.status_corrected,
            FieldStatus::SourceEmpty => self.status_source_empty,
        }
    }

    pub fn proposal_kind(&self, kind: ProposalKind) -> &'static str {
        match kind {
            ProposalKind::Value => self.kind_value,
            ProposalKind::Category => self.kind_category,
            ProposalKind::Flag => self.kind_flag,
        }
    }

    /// Who proposed a rule, with the person's own rules named as such.
    pub fn proposed_by_whom(&self, proposer: &str) -> String {
        let proposer = if proposer == Origin::MANUAL_PROPOSER {
            self.own_rule
        } else {
            proposer
        };
        format!("{} {proposer}", self.proposed_by)
    }

    pub fn step_kind(&self, kind: StepKind) -> &'static str {
        match kind {
            StepKind::ExtractValue => self.value_step,
            StepKind::ExtractFlag => self.flag_step,
            StepKind::Ignore => self.noise_step,
        }
    }

    pub fn on_multiple_mode(&self, mode: OnMultiple) -> &'static str {
        match mode {
            OnMultiple::LeaveEmpty => self.multiple_leave_empty,
            OnMultiple::First => self.multiple_first,
            OnMultiple::Last => self.multiple_last,
            OnMultiple::Join => self.multiple_join,
        }
    }

    pub fn decimal(&self, value: f64, places: usize) -> String {
        format!("{value:.places$}").replace('.', &self.decimal_separator.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The texts of one language as written in its source file.
    struct LanguageSource(&'static str);

    impl LanguageSource {
        const ALL: [Self; 2] = [
            Self(include_str!("english.rs")),
            Self(include_str!("german.rs")),
        ];
        const WORDS_LOOKED_AT: usize = 2;
        const RANGE: char = '–';
        const PHRASE_ENDS: [char; 6] = [':', ',', ';', '(', '·', '.'];

        /// The string literals that follow each occurrence of the marker.
        fn literals_after(text: &'static str, marker: &str) -> Vec<&'static str> {
            text.split(marker)
                .skip(1)
                .filter_map(|after| {
                    let literal = after.trim_start().strip_prefix('"')?;
                    literal.split('"').next()
                })
                .collect()
        }

        /// The singular and plural of every counted noun.
        fn counted_nouns(&self) -> Vec<(&'static str, &'static str)> {
            self.0
                .split("Counted {")
                .skip(1)
                .filter_map(|after| {
                    let fields = after.split('}').next()?;
                    let one = Self::literals_after(fields, "one:").into_iter().next()?;
                    let many = Self::literals_after(fields, "many:").into_iter().next()?;
                    Some((one, many))
                })
                .collect()
        }

        fn words(text: &str) -> impl Iterator<Item = &str> {
            text.split(|character: char| !character.is_alphabetic())
                .filter(|word| !word.is_empty())
        }

        /// The words counted nouns take in the plural where the singular differs, word by word:
        /// "Zeilen", "sind", "values".
        fn plural_words(&self) -> BTreeSet<&'static str> {
            self.counted_nouns()
                .into_iter()
                .flat_map(|(one, many)| {
                    Self::words(one)
                        .zip(Self::words(many))
                        .filter(|(singular, plural)| singular != plural)
                        .map(|(_, plural)| plural)
                })
                .collect()
        }

        /// The templates that put a count before a plural word, which reads "1 Zeilen" for one;
        /// the end of a range, as in "2–5 Zeichen", is plural for any count.
        fn counts_before_plurals(&self) -> Vec<&'static str> {
            let plurals = self.plural_words();
            Self::literals_after(self.0, "Template(")
                .into_iter()
                .filter(|template| {
                    template
                        .split(Template::GAP)
                        .skip(1)
                        .zip(template.split(Template::GAP))
                        .any(|(after, before)| {
                            let phrase = after.split(Self::PHRASE_ENDS).next().unwrap_or_default();
                            !before.ends_with(Self::RANGE)
                                && phrase.starts_with(' ')
                                && Self::words(phrase)
                                    .take(Self::WORDS_LOOKED_AT)
                                    .any(|word| plurals.contains(word))
                        })
                })
                .collect()
        }
    }

    #[test]
    fn no_text_puts_a_bare_count_before_a_plural() {
        for language in LanguageSource::ALL {
            assert!(!language.plural_words().is_empty());
            let wrong = language.counts_before_plurals();
            assert!(wrong.is_empty(), "use a counted noun in {wrong:#?}");
        }
    }

    #[test]
    fn a_language_is_read_from_any_locale_spelling() {
        for code in ["en", "EN", "en-US", "en_GB.UTF-8"] {
            assert_eq!(code.parse::<Language>(), Ok(Language::English));
        }
        assert_eq!("de_DE.UTF-8".parse::<Language>(), Ok(Language::German));
        assert!("xx-XX".parse::<Language>().is_err());
    }

    #[test]
    fn every_language_is_found_by_its_own_code() {
        for language in Language::ALL {
            assert_eq!(language.code().parse::<Language>(), Ok(language));
        }
    }

    #[test]
    fn numbers_use_the_decimal_separator_of_the_language() {
        assert_eq!(german::GERMAN.decimal(2.25, Texts::ONE_PLACE), "2,2");
        assert_eq!(german::GERMAN.percent(0.5), "50,0 %");
        assert_eq!(english::ENGLISH.percent(0.125), "12.5 %");
    }

    #[test]
    fn a_counted_noun_takes_the_singular_only_for_one() {
        assert_eq!(german::GERMAN.rows.of(1), "1 Zeile");
        assert_eq!(german::GERMAN.rows.of(0), "0 Zeilen");
        assert_eq!(english::ENGLISH.steps.of(2), "2 steps");
    }

    #[test]
    fn numbers_are_grouped_by_thousands_in_the_language() {
        assert_eq!(german::GERMAN.number(200_000), "200.000");
        assert_eq!(english::ENGLISH.number(1_234_567), "1,234,567");
        assert_eq!(german::GERMAN.number(999), "999");
        assert_eq!(german::GERMAN.number(0), "0");
    }

    #[test]
    fn warnings_are_worded_in_the_language() {
        let warning = Warning::ExtraFields {
            rows: 1,
            examples: vec!["line 3".to_string()],
        };
        assert!(
            german::GERMAN
                .warning(&warning)
                .starts_with("1 Zeile hat mehr Felder")
        );
        let dialect = Warning::DialectMismatch {
            recipe_delimiter: ',',
            recipe_encoding: splitter_core::TextEncoding::Utf8,
            file_delimiter: '\t',
            file_encoding: splitter_core::TextEncoding::Utf16Le,
        };
        assert_eq!(
            english::ENGLISH.warning(&dialect),
            "The file uses '\\t' and utf-16le, the recipe was made for ',' and utf-8"
        );
    }

    #[test]
    fn a_template_takes_its_values_in_order() {
        let template = Template("{} of {} rows ·");
        assert_eq!(template.fill(&[&3, &"40"]), "3 of 40 rows ·");
        assert_eq!(Template("no gap").fill(&[&1]), "no gap");
        assert_eq!(Template("{} and {}").fill(&[&1]), "1 and ");
    }

    #[test]
    fn problems_are_worded_in_the_interface_language() {
        let problem = Problem::new(
            ProblemKind::FileInUse,
            "the file is open in another program",
        )
        .at(Location::Column("Marke".into()));
        let words = &german::GERMAN.problems;
        assert_eq!(
            words.advice(problem.fixes[1]),
            "dann versuchen Sie es erneut"
        );
        assert_eq!(
            words.location(problem.location.as_ref().unwrap()),
            "Spalte 'Marke'"
        );
        assert_eq!(
            words.describe(&problem),
            "Die Datei ist in einem anderen Programm geöffnet (Spalte 'Marke')"
        );
    }
}
