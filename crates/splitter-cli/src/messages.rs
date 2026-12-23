pub const ABOUT: &str = "Split a messy CSV text column into clean columns";
pub const ABOUT_INSPECT: &str = "Show the detected dialect, the columns and sample values";
pub const ABOUT_PROFILE: &str =
    "Profile one column over all rows: its views as text and the suggestions with their rules";
pub const HELP_PROFILE_COLUMN: &str = "The column to profile";
pub const ABOUT_APPLY: &str =
    "Apply recipes to a CSV file without interaction, one recipe per column, into one output file";
pub const HELP_APPLY_RECIPE: &str =
    "A recipe to apply; repeat it for recipes that split other columns of the same file";
pub const LABEL_RECIPE: &str = "Recipe";
pub const HELP_STRICT: &str = "Exit with code 2 when the run produced warnings";
pub const HELP_BOM: &str = "Write a UTF-8 byte order mark so that Excel opens the file correctly";
pub const HELP_STATUS_COLUMN: &str = "Add a column that lists the fields needing attention per row";
pub const READING: &str = "while reading";
pub const HELP_DELIMITER: &str = "Override the detected delimiter (one character, or \\t for tab)";
pub const HELP_ENCODING: &str = "Override the detected encoding: utf-8, windows-1252, utf-16le, utf-16be (Excel's Unicode text, detected by its byte order mark), or utf-8-twice for UTF-8 that was converted twice (Ã¤ instead of ä)";
pub const HELP_HEADER_ROW: &str =
    "Read the column names from this row (counted from 1); the rows above it are left out";
pub const HELP_NO_QUOTES: &str = "Read quotes as plain characters, for files whose values contain single \" (inches) and whose fields are not quoted";
pub const HELP_LEAVE_OUT_EXTRA_FIELDS: &str = "Leave out the rows with more fields than the header, counted and listed, instead of cutting their extra fields off";
pub const LABEL_EXTRA_FIELDS_LEFT_OUT: &str = "Left out for extra fields";
pub const HELP_PREPARE: &str = "Prepare the cells with a ready-made rule for all columns: trim, collapse-spaces, non-breaking-spaces, invisible-characters or control-characters; repeat it for more rules";
pub const ERROR: &str = "error";

pub const LABEL_FILE: &str = "File";
pub const LABEL_ENCODING: &str = "Encoding";
pub const LABEL_DELIMITER: &str = "Delimiter";
pub const DELIMITER_ASSUMED: &str = "assumed: no delimiter splits the first rows evenly";
pub const LABEL_ROWS: &str = "Rows";
pub const LABEL_SHORT_ROWS: &str = "Short rows";
pub const LABEL_LEFT_OUT: &str = "Left out";
pub const EMPTY_UNNAMED_COLUMN: &str = "empty column without a name";
pub const EMPTY_UNNAMED_COLUMNS: &str = "empty columns without a name";
pub const EMPTY_ROW: &str = "empty row";
pub const EMPTY_ROWS: &str = "empty rows";
pub const ROW_ABOVE_HEADER: &str = "row above the header";
pub const ROWS_ABOVE_HEADER: &str = "rows above the header";
pub const LABEL_COLUMNS: &str = "Columns (filled rows)";
pub const LABEL_SAMPLE_VALUES: &str = "Sample values of";
pub const LABEL_PREPARATION: &str = "Preparation (cells changed)";
pub const LABEL_FINDINGS: &str = "What looks off";
pub const LABEL_CHARACTERS: &str = "Characters beyond letters, digits and ASCII punctuation";
pub const LABEL_LETTERS: &str = "Letters";
pub const LABEL_FOR_EXAMPLE: &str = "e.g.";
pub const NO_CELLS_CHANGED: &str = "none";
pub const HELP: &str = "help";
pub const NOTE: &str = "note";

pub const LABEL_OUTPUT: &str = "Output";
pub const LABEL_REPORT: &str = "Report";
pub const LABEL_COVERAGE: &str = "coverage";
pub const LABEL_RESIDUAL_ROWS: &str = "Rows with a non-empty residual";
pub const LABEL_WARNINGS: &str = "Warnings";

pub const ABOUT_INIT: &str = "Create a project folder with recipes/, tests/, log/ and out/";
pub const ABOUT_REVIEW: &str = "Review proposals for a column one at a time and build a recipe";
pub const HELP_COLUMN: &str = "The column to split (required for a new recipe)";
pub const HELP_RECIPE_PATH: &str = "The recipe file to create or resume";
pub const HELP_RECIPE_NAME: &str = "The recipe name inside the project (recipes/<NAME>.toml); defaults to the file name, plus the column if that name is taken by a recipe for another column";
pub const HELP_KEY_COLUMN: &str =
    "A column that identifies rows in reports, e.g. an article number";
pub const COLUMN_REQUIRED: &str = "--column is required when creating a new recipe";
pub const OTHER_COLUMN: &str = "the recipe splits a different column";
pub const PROJECT_REQUIRED: &str =
    "no project found: run `splitter init` first or pass --recipe with a file path";
pub const NO_DECISION_LOG: &str = "Outside a project no decision log is written.";
pub const PROJECT_CREATED: &str = "Created project";
pub const NEXT_STEP: &str = "Next: splitter review <CSV> --column <NAME>";
pub const RECIPE_SAVED: &str = "Recipe saved";
pub const LABEL_DECISIONS: &str = "Decisions";
pub const LABEL_STEPS: &str = "Steps";
pub const LABEL_DECISION_LOG: &str = "Decision log";

pub const LABEL_TOKENS: &str = "Tokens";
pub const LABEL_TOKENS_PER_CELL: &str = "per cell (average):";
pub const LABEL_LEARNED_UNITS: &str = "learned units:";
pub const LABEL_FREQUENT_TOKENS: &str = "most frequent:";

pub const ACTION_ACCEPT: &str = "accept";
pub const ACTION_IGNORE: &str = "ignore";
pub const ACTION_HARD_DECLINE: &str = "hard decline";
pub const ACTION_SOFT_DECLINE: &str = "soft decline";
pub const ACTION_SKIP: &str = "skip";
pub const ACTION_EDIT_PATTERN: &str = "edit regex";
pub const ACTION_KIND: &str = "type";
pub const ACTION_READ_FROM: &str = "reads from";
pub const ACTION_SEARCH_IN: &str = "search within a column";
pub const ACTION_MANUAL: &str = "manual";
pub const ACTION_NEXT_ALTERNATIVE: &str = "next alternative";
pub const ACTION_UNLESS: &str = "unless-pattern";
pub const ACTION_VOCABULARY: &str = "vocabulary";
pub const ACTION_RANGE: &str = "range";
pub const ACTION_ON_MULTIPLE: &str = "on-multiple";
pub const ACTION_DISCARD_EDITS: &str = "discard edits";
pub const ACTION_PREVIEW: &str = "preview table";
pub const ACTION_UNDO: &str = "undo";
pub const ACTION_NAME_RESIDUAL: &str = "name the residual as a column";
pub const ACTION_QUIT: &str = "quit + save";

pub const PROMPT_COLUMN_NAME: &str = "Column name (empty cancels):";
pub const PROMPT_MISSING_VALUE: &str = "Value when nothing is found (empty = unknown):";
pub const PROMPT_PATTERN: &str = "Regex (empty cancels):";
pub const PROMPT_USE_PATTERN: &str = "Use this pattern? [y/n]";
pub const PROMPT_STEP_KIND: &str = "Step type (number, empty cancels):";
pub const PROMPT_READ_FROM: &str = "Column the rule reads (number, empty cancels):";
pub const PROMPT_SEARCH_IN: &str =
    "Column to search for rules of its own, or to stop searching (number, empty cancels):";
pub const SEARCHED: &str = "searched";
pub const PROMPT_UNLESS: &str = "Unless-pattern (empty removes it):";
pub const PROMPT_RANGE: &str = "Range as 'min max', empty takes the suggestion, '-' removes it";
pub const PROMPT_ON_MULTIPLE: &str = "When a cell has several values (number):";
pub const PROMPT_TOGGLE_VALUES: &str = "Numbers to toggle, empty to finish:";
pub const PROMPT_RESIDUAL_NAME: &str = "Name of the residual column (empty cancels):";
pub const PRESS_ANY_KEY: &str = "Press any key to continue";
pub const SUGGESTED: &str = "suggested";
pub const INVALID_RANGE: &str = "enter two numbers: min max";

pub const HINT_RESIDUAL: &str = "The residual looks like one field";
pub const OF_ROWS: &str = "of rows";
pub const OF_ROWS_NON_EMPTY: &str = "of rows non-empty";
pub const FOR_EXAMPLE: &str = "e.g.";
pub const IF_ACCEPTED: &str = "if accepted";
pub const NO_MORE_PROPOSALS: &str = "No more proposals.";
pub const LABEL_PROPOSAL: &str = "Proposal";
pub const LABEL_OPEN: &str = "open";
pub const LABEL_UNIQUE: &str = "unique";
pub const LABEL_DISTINCT: &str = "distinct";
pub const SHARED_CLAIM: &str = "takes the same text as column";
pub const IN: &str = "in";
pub const ROWS: &str = "rows";
pub const LABEL_EDITED: &str = "(edited)";
pub const NOTE_TYPOS_NOT_CORRECTED: &str =
    "Typos are no longer corrected: that needs a plain list of words";
pub const LABEL_PATTERN: &str = "Pattern";
pub const LABEL_REGEX: &str = "Regex";
pub const LABEL_READS: &str = "Reads";
pub const LEFT_IN: &str = "Left in";
pub const READ_FROM: &str = "read from";
pub const FILLED_IN: &str = "filled in";
pub const LABEL_UNLESS: &str = "Unless";
pub const LABEL_SETTINGS: &str = "Settings";
pub const LABEL_RANGE: &str = "range";
pub const LABEL_ON_MULTIPLE: &str = "on multiple:";
pub const LABEL_MISSING_VALUE: &str = "missing:";
pub const LABEL_TOP: &str = "Top";
pub const LABEL_EXAMPLES: &str = "Examples";
pub const LABEL_NO_MATCH: &str = "No match";
pub const LABEL_ALTERNATIVES: &str = "Instead";
pub const LABEL_CORRECTIONS: &str = "Typos";
pub const READ_AS: &str = "as";
pub const LABEL_RESIDUAL: &str = "Residual";
pub const LABEL_LEFTOVERS: &str = "Leftovers";
pub const LABEL_ORIGINAL: &str = "Original";
pub const LABEL_PROPOSED: &str = "(proposed)";

pub const ABOUT_TEST: &str = "Compare the output of a recipe with a hand-made gold file";
pub const HELP_GOLD: &str =
    "CSV with the original column and the expected value of each output column";
pub const HELP_MIN_ROW_ACCURACY: &str =
    "Exit with code 1 when fewer rows than this share are fully right";
pub const LABEL_ROW_ACCURACY: &str = "Row accuracy";
pub const LABEL_MINIMUM: &str = "minimum";
pub const LABEL_NOT_PRODUCED: &str = "not produced by the recipe";
pub const LABEL_MISMATCHES: &str = "Mismatches";
pub const LABEL_MORE: &str = "more";
pub const LABEL_LINE: &str = "line";
pub const LABEL_EXPECTED: &str = "expected";
pub const LABEL_ACTUAL: &str = "got";

pub const ABOUT_CHECK: &str = "Show which files of a folder are accepted and which need a person; exits with code 1 while a file is open";
pub const HELP_FOLDER: &str = "A folder inside a project";
pub const HELP_APPLY_INPUT: &str =
    "The CSV file, or a folder: then every accepted, unchanged file is written again";
pub const FOLDER_NEEDS_PROJECT: &str = "while checking a folder, which works inside a project only";
pub const RECIPE_REQUIRED: &str =
    "give --recipe to split columns, or --out to write the file as read and prepared";
pub const FOLDER_APPLY_ARGUMENTS: &str =
    "a folder is applied with the recipes of its checks; --recipe and --out are for a single file";
pub const LABEL_FOLDER: &str = "Folder";
pub const LABEL_ACCEPTED: &str = "Accepted";
pub const OF: &str = "of";
pub const CHECK_ACCEPTED: &str = "accepted";
pub const CHECK_IN_PROGRESS: &str = "in progress";
pub const CHECK_UNREADABLE: &str = "cannot be read";
pub const CHECK_READING_DOES_NOT_FIT: &str = "the reading does not fit: look at it in splitter-gui";
pub const CHECK_UNKNOWN_COLUMNS: &str = "new columns: check them in splitter-gui";
pub const CHECK_READY: &str = "ready to accept";
pub const CHECK_REVIEW: &str = "review";
pub const RECIPES_OF: &str = "the recipes of";
pub const ITS_OWN_RECIPES: &str = "it changed, and its own recipes";
pub const RAN_WITHOUT_WARNINGS: &str = "ran without warnings";
pub const CHECKS_OF: &str = "the checks of";
pub const ITS_OWN_CHECKS: &str = "it changed, and its own checks";
pub const DID_NOT_FIT: &str = "do not fit";
pub const STATE_NEW: &str = "new";
pub const STATE_CHANGED: &str = "changed since it was accepted";
pub const ROWS_WRITTEN_TO: &str = "rows written to";
pub const NOTHING_TO_WRITE: &str = "every column is kept, nothing to write";
pub const SKIPPED_NOT_ACCEPTED: &str = "skipped, not accepted";
