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
pub const CHOOSE_COLUMN: &str = "Choose a column";
pub const FILLED: &str = "filled";
pub const KEY_COLUMN: &str = "Key column";
pub const KEY_COLUMN_HINT: &str =
    "Optional: a column that identifies rows in reports, e.g. an article number";
pub const NO_KEY_COLUMN: &str = "(none)";

pub const RECIPE_FILE: &str = "recipe";
pub const WITHOUT_DECISION_LOG: &str = "no decision log";
pub const NO_DECISION_LOG: &str = "Outside a project no decision log is written. Create a project on the start screen to log decisions.";
pub const UNDO: &str = "Undo";
pub const UNDO_HINT: &str = "Undo the last decision (U or Ctrl+Z)";
pub const MANUAL_RULE: &str = "Manual rule…";
pub const MANUAL_RULE_HINT: &str = "Add a column from your own regular expression";
pub const APPLY_HINT: &str = "Split every row of the CSV with the recipe and write a new file";
pub const COLUMN_DONE: &str = "Column done";
pub const COLUMN_DONE_HINT: &str =
    "Save the recipe, mark the column as split and go on with the next column of the file";
pub const BACK_TO_COLUMNS: &str = "Back to columns";
pub const BACK_TO_COLUMNS_HINT: &str =
    "Save the recipe and go back to the columns; the column stays in progress";
pub const OTHER_FILE: &str = "Other file…";
pub const OTHER_FILE_HINT: &str =
    "Open another file; recipes for the same columns are offered there";
pub const CLOSE_FILE: &str = "Close";

pub const CHECKS_NOT_SAVED: &str = "No project: checks are not saved";
pub const OF: &str = "of";
pub const COLUMNS_CHECKED: &str = "columns checked";
pub const TO_CHECK: &str = "To check";
pub const NOTHING_TO_CHECK: &str = "No text left to check.";
pub const LOOK_FINE: &str = "Look fine";
pub const LOOKS_FINE: &str = "looks fine";
pub const KEEP_ALL: &str = "Keep all as they are";
pub const KEEP_ALL_HINT: &str =
    "These columns have one or two parts per value, such as numbers, codes or dates";
pub const IN_PROGRESS: &str = "in progress";
pub const SPLIT_STATE: &str = "split";
pub const KEPT: &str = "kept";
pub const SPLIT_WITH: &str = "Split with";
pub const KEPT_AS_IT_IS: &str = "kept as it is";
pub const COLUMNS_KEPT_AS_THEY_ARE: &str = "columns kept as they are";
pub const UNKNOWN_COLUMN: &str = "the file has no column";
pub const ALL_COLUMNS_CHECKED: &str = "All columns are checked.";
pub const ALL_COLUMNS_CHECKED_HINT: &str = "Every column is kept as it is or split with a recipe. Accept the file to write its split output, or reopen a column to change it.";
pub const CHOOSE_COLUMN_LEFT: &str = "Choose a column on the left.";
pub const PARTS_PER_VALUE: &str = "parts per value";
pub const PARTS_PER_VALUE_HINT: &str = "Average number of words and numbers per filled value, from the first rows; from three on a column counts as text to split";
pub const SPLIT: &str = "Split…";
pub const CONTINUE_SPLITTING: &str = "Continue splitting…";
pub const SPLIT_HINT: &str = "Review suggestions for this column with the chosen recipe (Enter)";
pub const KEEP_AS_IT_IS: &str = "Keep as it is";
pub const KEEP_HINT: &str = "The column needs no splitting; go on with the next one (K)";
pub const REVIEW_AGAIN: &str = "Review again…";
pub const REVIEW_AGAIN_HINT: &str = "Open the review of this column with its recipe";
pub const REOPEN: &str = "Reopen";
pub const REOPEN_HINT: &str = "Take back the decision; the column goes back on the list";
pub const THEN_COLUMNS: &str =
    "Then go through its columns: keep the ones that are fine, split the others.";
pub const RECIPE_SAVED: &str = "Recipe saved to";
pub const DECISIONS: &str = "decisions";
pub const DECISION_LOG: &str = "Decision log:";

pub const NO_STEPS: &str = "No steps yet. Accept a proposal to add one.";
pub const NOISE: &str = "(noise)";
pub const RESIDUAL: &str = "Leftover text";
pub const OF_ROWS: &str = "of rows";
pub const IF_ACCEPTED: &str = "if accepted";
pub const LEFTOVERS: &str = "Most frequent leftovers";
pub const FOR_EXAMPLE: &str = "e.g.";
pub const RESIDUAL_COLUMN: &str = "Column for the leftover text";
pub const RESIDUAL_COLUMN_HINT: &str =
    "The leftover text is written to this column; name it after the field it holds";
pub const RENAME: &str = "Rename";
pub const PREVIEW: &str = "Preview";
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
pub const NO_MORE_PROPOSALS_HINT: &str =
    "Add a manual rule, name the leftover column, or go on with another column or file.";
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
pub const FILE_OUTPUT_TITLE: &str = "Write the split file";
pub const LEFT_OUT: &str = "Not finished, so left as they are:";
pub const WRITE_OUTPUT: &str = "Write split file…";
pub const WRITE_OUTPUT_HINT: &str =
    "Write one new file in which every column that is done is split with its recipe";
pub const NOTHING_SPLIT_YET: &str = "No column is split yet.";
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

pub const REVIEW_TAB: &str = "Review";
pub const REVIEW_TAB_HINT: &str = "Work through the suggestions and build the recipe";
pub const TEST_TAB: &str = "Test";
pub const APPLY_TAB: &str = "Apply";

pub const PROGRESS: &str = "Progress";
pub const IN_COLUMNS: &str = "of the text is in columns";
pub const PROGRESS_HINT: &str = "Share of letters and digits taken by the recipe, \
counted over the sample; light: after accepting the current suggestion. \
Naming the leftover column counts as the rest.";
pub const TO_DO: &str = "To do";
pub const WEAKER: &str = "weaker suggestions";
pub const NEW: &str = "new";
pub const NEW_HINT: &str = "Found after your last decision";
pub const NAME_LEFTOVER_TASK: &str = "Name the leftover column";
pub const DONE: &str = "Done";
pub const STEP_DETAILS_HINT: &str = "Show the rule and remove the step";
pub const REMOVE_STEP: &str = "Remove from recipe";
pub const REMOVE_STEP_HINT: &str =
    "The text this step takes goes back to the suggestions (undo with U)";
pub const NEVER: &str = "never";
pub const NOT_NOW: &str = "not now";
pub const VALUE_STEP: &str = "value";
pub const FLAG_STEP: &str = "yes/no";
pub const NOISE_STEP: &str = "noise";

pub const SPREAD_ROWS: &str = "Spread over the sample";
pub const ROWS_WITHOUT_MATCH: &str = "Without a match";
pub const ROWS_NEEDING_ATTENTION: &str = "Needing attention";
pub const NO_ROWS_SELECTED: &str = "No sample rows fall into this group.";

pub const ADDED_COLUMN: &str = "Added column";
pub const ADDED_NOISE_RULE: &str = "Added a rule for noise";
pub const IGNORED_AS_NOISE: &str = "ignored as noise";
pub const DECLINED_FOR_NOW: &str = "declined for this session";
pub const DECLINED_FOR_GOOD: &str = "will not be proposed again";
pub const RESIDUAL_RENAMED: &str = "Leftover column named";
pub const REMOVED_STEP: &str = "Removed";
pub const UNDONE: &str = "Undone";

pub const CSV_STEP: &str = "Choose the CSV file";
pub const CHOOSE_RECIPE: &str = "choose a recipe first";
pub const UNREADABLE: &str = "unreadable";
pub const TEXT_TO_SPLIT: &str = "text to split";
pub const OPEN_RECIPE: &str = "Open…";
pub const OPEN_RECIPE_HINT: &str =
    "Use another existing recipe; a recipe for another column switches the column";
pub const NEW_RECIPE_AS: &str = "New as…";
pub const NEW_RECIPE_AS_HINT: &str = "Start a new recipe under a name of your choice";

pub const ABOUT: &str =
    "Graphical review for splitter. Naming a column or a recipe starts the review right away.";
pub const HELP_CSV: &str = "The CSV file or folder to open";
pub const HELP_COLUMN: &str = "The column to split";
pub const HELP_RECIPE_PATH: &str = "The recipe file to create or resume";
pub const HELP_RECIPE_NAME: &str =
    "The recipe name, in the project's recipes folder or next to the CSV file";

pub const NEW_HERE: &str = "New here?";
pub const TRY_PRACTICE: &str = "Practise with example data";
pub const TRY_PRACTICE_HINT: &str = "A short guided review of example data in a temporary folder; \
none of your files are touched";
pub const PRACTICE: &str = "Practice";
pub const PRACTICE_DONE: &str =
    "Well done, that is all you need. End the practice to start with your own file.";
pub const PRACTICE_ENDED: &str = "Practice ended. Choose your own file to start.";
pub const END_PRACTICE: &str = "End practice";
pub const END_PRACTICE_HINT: &str = "Go back to the start screen";
pub const SKIP_LESSON: &str = "Skip this";
pub const LESSON_ACCEPT: &str = "The top suggestion is selected. Check the highlighted matches in the preview, then press Accept (or A).";
pub const LESSON_RENAME: &str =
    "Change the suggested column name before accepting the next suggestion.";
pub const LESSON_FILTER: &str =
    "Choose 'Without a match' above the preview to see the rows a suggestion misses.";
pub const LESSON_DECLINE: &str =
    "Decline a suggestion you don't want: Not now (D) or Ignore as noise (I).";
pub const LESSON_UNDO: &str =
    "Every decision can be undone: press Undo (U) or click Undo in the message.";
pub const LESSON_INSPECT: &str = "Click a step under Done to see its rule and how to remove it.";
pub const LESSON_TEST: &str = "Open the Test tab: it checks the recipe against rows split by hand.";

pub const SAME_COLUMNS_AS: &str = "Same columns as";
pub const TAKEN_OVER_CLEAN: &str =
    "its checks were taken over, and a dry run of its recipes found nothing to look at.";
pub const TAKEN_OVER_TO_REVIEW: &str =
    "its checks were taken over; a dry run raised warnings, so review";
pub const CHECK_EVERY_COLUMN_FIRST: &str = "Check every column before accepting the file.";
pub const ACCEPT_FILE: &str = "Accept file";
pub const ACCEPT_AND_NEXT: &str = "Accept and open the next file";
pub const ACCEPT_FILE_HINT: &str =
    "Writes the split file, if a column is split, and marks the file as accepted";
pub const FILE_ACCEPTED_WRITTEN: &str = "Accepted; written to";
pub const FILE_ACCEPTED_NOTHING_WRITTEN: &str =
    "Accepted; every column is kept, so nothing is written.";
pub const NEXT_FILE: &str = "Next file";
pub const BACK_TO_FOLDER: &str = "Back to folder";
pub const FILES_ACCEPTED_SHORT: &str = "files";

pub const FILE_NEW: &str = "new";
pub const FILE_ACCEPTED: &str = "accepted";
pub const ACCEPTED_FILES: &str = "Accepted";
pub const FILE_CHANGED: &str = "changed";
pub const FILE_CHANGED_HINT: &str =
    "The file changed since it was accepted. Check it again and accept it to write a new output.";
pub const OPEN_FILE: &str = "Open";
pub const CONTINUE_FILE: &str = "Continue";
pub const CHECK_FILE_AGAIN: &str = "Check again";
pub const CSV_FILES_LOWER: &str = "CSV files";
pub const OTHER_FOLDER: &str = "Other folder…";
pub const OPEN_FOLDER: &str = "Open folder…";
pub const OPEN_FOLDER_HINT: &str = "Work through every CSV file of a folder, one after another";
pub const OR_FOLDER: &str = "Or check a whole folder:";
pub const FILES_ACCEPTED: &str = "files accepted";
pub const NO_FILE_LEFT: &str = "No file left to check.";
pub const NO_CSV_FILES: &str = "There are no CSV files in this folder.";
pub const COLUMNS_PREFIX: &str = "Columns:";
pub const FOLDER_NEEDS_PROJECT: &str = "A folder is checked inside a project.";
pub const FOLDER_NEEDS_PROJECT_HINT: &str = "The project keeps which files and columns are checked, the recipes and the log, so the work survives closing the window. It is a few files and folders next to your data.";
pub const CREATE_PROJECT_HERE: &str = "Create project in this folder";
pub const ALL_FILES_ACCEPTED: &str = "All files are accepted.";
pub const FILES: &str = "Files";
pub const ROWS_WRITTEN: &str = "Rows written";
pub const KEPT_COLUMNS: &str = "Columns kept";
pub const SPLIT_COLUMNS: &str = "Columns split";
pub const COLUMN_NEEDS_FILE: &str = "--column, --recipe and --name need a CSV file, not a folder.";
