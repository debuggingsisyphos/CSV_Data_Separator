pub const WINDOW_TITLE: &str = "splitter";
pub const APP_NAME: &str = "splitter";
pub const TAGLINE: &str =
    "Split a messy CSV text column into clean columns, one proposal at a time.";
pub const DROP_HINT: &str = "Choose a CSV file or drop it onto this window.";
pub const BROWSE: &str = "Browse…";
pub const DISMISS: &str = "×";
pub const CSV_FILES: &str = "CSV files";
pub const RECIPE_FILES: &str = "Recipes";

pub const CSV_FILE: &str = "CSV file";
pub const DELIMITER: &str = "delimiter";
pub const ROWS: &str = "rows";
pub const PROJECT: &str = "Project";
pub const NO_PROJECT: &str = "No project";
pub const NO_PROJECT_HINT: &str = "The recipe is saved as a single file next to the CSV and no decision log is written. \
A project keeps recipes, gold files, decision logs and output together.";
pub const CREATE_PROJECT: &str = "Create project…";
pub const CREATE_PROJECT_HINT: &str =
    "Choose a folder for recipes/, tests/, log/ and out/; decisions are then logged";
pub const RECIPE: &str = "Recipe";
pub const NEW_RECIPE: &str = "A new recipe will be created.";
pub const RESUMES_RECIPE: &str = "Resumes the existing recipe:";
pub const STEPS: &str = "steps";
pub const COLUMN: &str = "Column";
pub const LOWERCASE_COLUMN: &str = "column";
pub const COLUMN_TO_SPLIT: &str = "Column to split";
pub const CHOOSE_COLUMN: &str = "Choose a column";
pub const FILLED: &str = "filled";
pub const KEY_COLUMN: &str = "Key column";
pub const KEY_COLUMN_HINT: &str =
    "Optional: a column that identifies rows in reports, e.g. an article number";
pub const NO_KEY_COLUMN: &str = "(none)";
pub const SAMPLE_VALUES: &str = "Sample values of";
pub const START_REVIEW: &str = "Start review";
pub const NO_CSV: &str = "open a CSV file first";

pub const RECIPE_FILE: &str = "recipe";
pub const WITHOUT_DECISION_LOG: &str = "no decision log";
pub const NO_DECISION_LOG: &str = "Outside a project no decision log is written. Create a project on the start screen to log decisions.";
pub const UNDO: &str = "Undo";
pub const UNDO_HINT: &str = "Undo the last decision (U or Ctrl+Z)";
pub const MANUAL_RULE: &str = "Manual rule…";
pub const MANUAL_RULE_HINT: &str = "Add a column from your own regular expression";
pub const APPLY: &str = "Apply to file…";
pub const APPLY_HINT: &str = "Split every row of the CSV with the recipe and write a new file";
pub const TEST_GOLD: &str = "Test with gold file…";
pub const FINISH: &str = "Finish";
pub const FINISH_HINT: &str = "Save the recipe, close the decision log and go back to the start";
pub const RECIPE_SAVED: &str = "Recipe saved to";
pub const DECISIONS: &str = "decisions";
pub const DECISION_LOG: &str = "Decision log:";

pub const NO_STEPS: &str = "No steps yet. Accept a proposal to add one.";
pub const NOISE: &str = "(noise)";
pub const RESIDUAL: &str = "Leftover text";
pub const OF_ROWS: &str = "of rows";
pub const NOW: &str = "now";
pub const IF_ACCEPTED: &str = "if accepted";
pub const RESIDUAL_BAR_HINT: &str =
    "Share of rows that still have leftover text: light now, dark after accepting the proposal";
pub const LEFTOVERS: &str = "Most frequent leftovers";
pub const HINT_RESIDUAL: &str = "Looks like one field of its own: name the leftover column";
pub const FOR_EXAMPLE: &str = "e.g.";
pub const RESIDUAL_COLUMN: &str = "Column for the leftover text";
pub const RESIDUAL_COLUMN_HINT: &str =
    "The leftover text is written to this column; name it after the field it holds";
pub const RENAME: &str = "Rename";
pub const PREVIEW: &str = "Preview";
pub const SAMPLE_ROWS: &str = "sample rows";
pub const PREVIEW_HINT: &str =
    "Evenly spaced rows of the column, split by the recipe and the current proposal";
pub const NO_PREVIEW: &str = "No preview available.";

pub const COLUMN_NAME: &str = "Column name";
pub const COLUMN_NAME_HINT: &str = "e.g. Cores";
pub const ACCEPT: &str = "Accept";
pub const ACCEPT_HINT: &str =
    "Add the proposal to the recipe as a column with this name (A, or Enter in the name field)";
pub const ACCEPT_NEEDS_NAME: &str = "Enter a column name first";
pub const IGNORE: &str = "Ignore as noise";
pub const IGNORE_HINT: &str = "Remove the matched text from the leftovers without making a column";
pub const HARD_DECLINE: &str = "Never propose";
pub const HARD_DECLINE_ASK: &str = "Never propose…";
pub const CONFIRM_HARD_DECLINE: &str = "Never propose this again?";
pub const CANCEL: &str = "Cancel";
pub const HARD_DECLINE_HINT: &str =
    "Decline for good: the recipe remembers it and it is not proposed again";
pub const SOFT_DECLINE: &str = "Not now";
pub const SOFT_DECLINE_HINT: &str = "Decline for this session only";
pub const SKIP: &str = "Skip";
pub const SKIP_HINT: &str = "Move the proposal to the end of the queue";

pub const NO_MORE_PROPOSALS: &str = "No more proposals.";
pub const NO_MORE_PROPOSALS_HINT: &str = "Add a manual rule, name the leftover column, or finish.";
pub const PROPOSAL: &str = "Proposal";
pub const OPEN: &str = "open";
pub const PROPOSED_BY: &str = "Proposed by";
pub const EDITED: &str = "edited";
pub const EDITED_HINT: &str = "You changed the proposal; Discard edits under Refine restores it";
pub const COVERAGE: &str = "coverage";
pub const COVERAGE_HINT: &str = "Share of rows in which the proposal finds a value";
pub const UNIQUE: &str = "unique";
pub const UNIQUE_HINT: &str =
    "Share of matching rows in which the proposal finds exactly one value";
pub const AMBIGUOUS_HINT: &str = "Rows in which the proposal finds more than one value";
pub const DISTINCT: &str = "values";
pub const REFINE: &str = "Refine proposal";
pub const ADVANCED_REGEX: &str = "Regex (advanced)";
pub const REGEX: &str = "Regex";
pub const ENTER_REGEX: &str = "Enter a regular expression.";
pub const USE_REGEX: &str = "Use this regex";
pub const RESET_TEXT: &str = "Reset";
pub const UNLESS: &str = "Unless";
pub const UNLESS_HINT: &str = "Rows whose text matches this regex are left out of the step";
pub const UNLESS_PLACEHOLDER: &str = "optional regex";
pub const SET: &str = "Set";
pub const DISCARD_EDITS: &str = "Discard edits";
pub const DISCARD_EDITS_HINT: &str = "Go back to the proposal as it was suggested";
pub const RANGE: &str = "Range";
pub const RANGE_HINT: &str = "Numbers outside this range are reported as out of range";
pub const SUGGEST: &str = "Suggest";
pub const REMOVE: &str = "Remove";
pub const ON_MULTIPLE: &str = "Several values";
pub const ON_MULTIPLE_HINT: &str = "What to write when a cell contains more than one value";
pub const MISSING_VALUE: &str = "When nothing is found";
pub const MISSING_VALUE_HINT: &str = "Written when a row has no value; empty leaves the cell empty";
pub const VOCABULARY: &str = "Values";
pub const VOCABULARY_HINT: &str = "Untick values that do not belong to this column";
pub const NO_MATCH: &str = "Rows without a match…";
pub const ALTERNATIVES: &str = "Alternatives";
pub const NEXT_ALTERNATIVE: &str = "Show next alternative";
pub const ORIGINAL: &str = "Original";
pub const ORIGINAL_HINT: &str =
    "Highlighted and underlined: what the proposal takes. Shaded: what the recipe already takes.";
pub const PROPOSED: &str = "(proposed)";
pub const PROPOSED_COLUMN_HINT: &str = "The column the proposal would add";

pub const MANUAL_RULE_TITLE: &str = "Manual rule";
pub const STEP_KIND: &str = "Step type";
pub const ADD_RULE: &str = "Add to recipe";

pub const APPLY_TITLE: &str = "Apply the recipe";
pub const APPLY_INTRO: &str = "Splits every row of";
pub const OUTPUT_FILE: &str = "Output file";
pub const STATUS_COLUMN: &str = "Add a status column";
pub const STATUS_COLUMN_HINT: &str = "Lists the fields needing attention per row";
pub const BYTE_ORDER_MARK: &str = "Write a byte order mark";
pub const BYTE_ORDER_MARK_HINT: &str = "Lets Excel recognise the file as UTF-8";
pub const RUN_APPLY: &str = "Apply";
pub const REPORT: &str = "Report:";
pub const NEEDS_ATTENTION: &str = "needs attention";
pub const WRITTEN_TO: &str = "written to";
pub const RESIDUAL_ROWS: &str = "Rows with leftover text";

pub const TEST_TITLE: &str = "Test with a gold file";
pub const TEST_INTRO: &str =
    "A gold file holds the original column and the expected value of each output column.";
pub const GOLD_FILE: &str = "Gold file";
pub const MIN_ROW_ACCURACY: &str = "Minimum row accuracy";
pub const RUN_TEST: &str = "Test";
pub const NOT_PRODUCED: &str = "not produced by the recipe";
pub const ROW_ACCURACY: &str = "of rows fully correct";
pub const MINIMUM: &str = "minimum";
pub const PASSED: &str = "passed";
pub const FAILED: &str = "below the minimum";
pub const MISMATCHES: &str = "Mismatches";
pub const LINE: &str = "Line";
pub const EXPECTED: &str = "Expected";
pub const ACTUAL: &str = "Got";
