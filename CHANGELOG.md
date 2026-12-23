# Changelog

Changes that users of `splitter` and `splitter-gui` notice. A release's notes are taken from its section
here and from those of the versions since the release before it. Earlier versions are
described on the [Releases page](https://github.com/debuggingsisyphos/CSV_Data_Separator/releases).

**Version numbers** follow [Semantic Versioning](https://semver.org): `major.minor.patch`. The largest change
in a release decides, and the numbers after it go back to 0.

| Part | Moves with | Examples |
|---|---|---|
| major | a breaking change: something that worked needs a change by its user | a saved recipe, project or checklist no longer loads, or a recipe gives other output; an option, exit code or report field of the command line is removed or changes its meaning |
| minor | a new feature | a new kind of rule, sorting the tables, a new option |
| patch | a fix or a small improvement of what is there | a corrected bug, a clearer message, more speed |

Not breaking: other suggestions for the same column, a changed window, and older versions refusing recipes
that use a newer feature. A fix that corrects wrong output is a patch, and its entry here says so.

**When it moves:** the commit that completes a feature or makes a breaking change also raises the version (in
`Cargo.toml` and `Cargo.lock`) and renames **Unreleased** here to it. Several features make several versions,
so not every version gets a tag or a release. Fixes wait under **Unreleased** for the next version, or for a patch
release of their own.

## 0.10.0

### New

- **A tick beside each open column** in the list of step 2 leaves the column as it is without opening it.
  Columns that are done have an arrow in the same place that takes the decision back.

## 0.9.1

### Fixed

- **Reopen** (Wieder öffnen) works on every split column. Where the column for the leftover text had been
  renamed, the click did nothing. The column is in progress again and keeps its rules.

## 0.9.0

### New

- **Suggestions in step 2 (Spalte) take effect with one click** and are undone in the same place, also after
  the file was closed. Each one asks what to add and to which step: a preparation in step 1, or a rule in
  step 3. Nothing is chosen beforehand, and nothing waits to be accepted later.
- The suggestions are always shown with their number, also on columns already kept or split and when nothing
  was found.
- The **key column** is chosen in step 1 and saved with the reading.

### Changed

- "Treat as empty" and corrected spellings now change the original column in the output too; before, they
  only changed what was split from it.
- Splitting is no longer offered as a suggestion. A column of several parts is marked **can be split**, and
  the button at the bottom leads on to step 3.
- **Another recipe…** is in the header of step 3.
- While only one file of a folder was worked on, changes to its reading also change the folder's, so that the
  next files are read the same way; before, only the very first confirmation did.
- Opening a column in step 3 and leaving without a decision no longer creates an empty recipe.
- The decision log is at schema 6: `suggestion_answered` no longer has `pre_set`.

## 0.8.0

### New

- **Tables sort by a click on a column name**, in step 1 (**Datei**) and step 3 (**Werte**): ascending,
  descending, then the order of the file again. Numbers sort as numbers in the column's notation, texts
  without regard to upper case and umlauts, and empty cells come last. The filters keep working, rows keep
  their row numbers, and in step 1 the header stays on top and **Änderung n von m** follows the order
  shown. Sorting is only for looking: the output keeps the order of the file.

### Changes

- In the regex fields, the pair of brackets at the cursor is underlined instead of filled with color. The
  fill hid the cursor beside a bracket, so that it looked as if the bracket itself would be deleted.
- Resting the pointer on a component of a regex highlights it in place, and the box below holds only the
  explanation instead of repeating the component.

## 0.7.0

### New

- **Rules can read a column another rule extracted.** Where the useful text sits between a fixed beginning
  and a fixed end, extract that block first, then choose it under **Liest aus** for the other rules: they
  no longer see the noise around it. Coverage counts only rows in which the block is filled, and the
  preview shows the block. In the terminal: `l`.
- **Darin weitersuchen** on an extracted column suggests rules for its text, in a group of their own, and
  **Übrig in …** names what no rule reads yet. In the terminal: `c`.
- Editing a column others read shows how many of their values change; removing it asks first, names the
  rules that go with it, and is undone in one step.
- Recipes that use this have `format_version = 2`, which older versions refuse. All other recipes stay as
  they are and give the same output.

### Changes

- **Regexes are easier to edit.** The regex fields (a rule's regex, **Außer** and the replacement rule with
  **Regex** on) color their components. Brackets take a color by depth, the pair at the cursor lights up,
  and a bracket without a partner is red and underlined while you type. Resting the pointer on a component
  explains it; on a bracket, the explanation shows the whole group.
- **Editing the regex of a word list keeps the typo correction.** Deleting words from the regex or adding
  some with `|` used to turn the list into a plain regex that no longer corrected typos, without a word. Now
  it stays a word list, the same as ticking its words. If a change makes it more than a list of words, the
  review says **Korrigiert keine Tippfehler mehr** before you use it. Saved recipes give the same output.
- The `^` in the message about an invalid regex points at the right character.
- Releases hold binaries for Linux and Windows only. On macOS, build splitter from source.

## 0.6.1

### Changes

- **The review shows every row.** The preview in step 3 is the whole column, to scroll through as in
  steps 1 and 2, with row numbers. Its filters (**Ohne Treffer**, **Mit Handlungsbedarf**,
  **Korrigierte Tippfehler**) count all rows, and **Werte der Regel** lists what the open suggestion
  writes, with its rows a click away. Suggestions are still found and measured on the sample.
- **One rule editor.** Every rule has a type, **Wert**, **ja/nein** or **Rauschen**, that can be changed
  before accepting: a suggested value can become a yes/no column or be removed as noise, and back
  without losing its range or other settings. The accept button names the type.
- **Eigene Regel** opens an empty rule in the review instead of a dialog: the same refinements, the whole
  column and the value list as for a suggestion, and **Schließen** (Esc) to leave it.
- **Bearbeiten** on a done step opens it again; the changed step keeps its place in the recipe, and Undo
  brings the old one back. The decision log calls this `edit_step`.
- In `splitter review`, `t` changes the type of the open suggestion.
- **Light mode.** **Darstellung** on the start card chooses **Hell**, **Dunkel** or **Wie das System**
  (the default); the window changes at once and `settings.toml` keeps the choice. In the light theme,
  highlights, links, warnings and the key hints on buttons are darkened so they stay readable.

## 0.6.0

### Changes

- **A broken `project.toml` is reported**, with its line and column, instead of being taken for no
  project; before, the window then silently saved no checks.
- An invalid regular expression in a recipe names its step and where it stands in the file:
  `the regular expression of step stp_cpu (CPU) is not valid --> cpus.toml:35:12`.
- In a scripted `splitter review`, an empty answer to the column name takes the suggested name.
- The delimiters are named in the window: **Semikolon ( ; )**, **Komma ( , )**, **Tabulator**,
  **Senkrechter Strich ( | )**.
- The rule editor opens with the cursor in **Ersetzen**.
- Counts in the step bar, the residual and the folder use the language's number format (1.234 in
  German).
- Article and row numbers (whole, all different, rising) get no distribution of amounts and no
  amount suggestions.
- Singular and plural (`bottle`, `bottles`) are no longer spelling variants of each other.
- The length view no longer counts a value as much longer when most values share one length and it
  is a character or two longer.
- A file whose first line is a bare title above a comma table (`Artikelliste` alone) no longer reads
  as one column without a word: the finding offers the comma, and then the header row.
- Counts read in the singular for one in both languages, verbs included: "1 Betrag ist null",
  "in 1 Zeile", "1 row has more fields than the header".
- **Output next to the file.** Outside a project the window writes the split file and the recipe
  into the input's folder, named `<file>_split.csv` or after the recipe; the short fingerprint is
  added only when that name already holds the output of another file. A project's `out/` folder is
  unchanged.
- **A byte order mark for Excel by default** in the window and in projects with a German (or other
  semicolon) locale, so that Excel shows umlauts; the box reads **Für Excel: Byte Order Mark (BOM)
  schreiben**. `splitter apply` keeps `--bom`.
- A file that mixes UTF-8 and windows-1252 lines is named as such, with the cells that are UTF-8.
- **Rows with more fields than the header can be left out**: a switch in step 1 and
  `--leave-out-extra-fields`, offered on the finding. They are counted, and the report and `inspect`
  list their lines.
- The window writes the output on a thread of its own and shows that it is working.
- The rule editor counts the changed cells once typing pauses, and stops a count a newer one
  replaces.
- **Delimiters are scored, not all-or-nothing.** A file with a few irregular rows is no longer read
  as one `;` column: each candidate is judged by how many rows agree on its number of fields and how
  many rows it splits, and it must split the header row. A delimiter that does not occur is never
  taken. When the evidence is weak the window says **angenommen** (assumed) instead of **erkannt**,
  and `inspect` says `(assumed …)`. A reading that gives one column while another delimiter would
  split the file is a finding that stops the file, with **Read with , between the fields** as its
  repair.
- **The review promises what `apply` writes.** Coverage counts the rows that get a value, so rows
  where several different values were found no longer count as covered, and the preview shows
  *ambiguous* where `apply` leaves the field empty. The text of such rows stays in the residual.
- `apply` refuses to write over the file it reads.
- An Excel workbook saved under a `.csv` name, or a file that is not text, stops with a problem that
  says so, and for a workbook how to save it as CSV.
- Text converted twice through Latin-1 (`ß` as `Ã` and an invisible control character) is recognised
  and repaired by **Read repaired** / `--encoding utf-8-twice`; its control characters are no longer
  offered for removal.
- **One place to move on.** A bar along the bottom of every screen holds the way back on the left
  (Alt+↑) and the way on at the right, filled and taking Enter when it is the recommended move, with a
  sentence on where things stand: **Open** on the start card; **Create project in this folder** and
  **Continue to 2: check columns** in a folder; **Leave as is**, **Continue to 3**, **Next column**,
  **Keep all as they are**, **Accept file** and **Next file** on a column; **Column done** and
  **End practice** in the review. Headers only say what is open: **Close**, **Other file…** and
  **Other folder…** became **‹ Other file or folder**, and the start card it leads to keeps the path
  that was open.
- Enter on a column with nothing to change leaves it as it is and opens the next column; **Split
  anyway…** is a click.
- **How a file is read is explicit.** A title above the table is no longer skipped silently: splitter
  stops with "rows 1–3 look like a title above the table" and proposes the header row. In the window the
  error card offers **Read from row 4**; on the command line `--header-row 4` reads it. `--no-quotes`
  reads `"` as a plain character. In a project the reading is kept in `checks.toml`, for a file or for a
  whole folder, and used by the window and every command; **Read repaired** is kept there too.
- Rows without a single value are left out, also from the split file, and the file header says how
  many.
- Misspelt keys in a `normalize` operation are rejected instead of ignored.
- **Preparation rules change the cells before anything else sees them.** A reading in `checks.toml`
  holds a list of rules under `prepare`, written like a recipe's `normalize` operations, for all
  columns, all `except` some, or only the named `columns`. New ready-made operations:
  `non_breaking_spaces`, `invisible_characters`, `control_characters` and `collapse_spaces`;
  `replace` and `regex_replace` gain `whole_cell` for placeholders such as `n/a`. Every layer, the
  dry run and the output read the prepared cells, so a cleaned file needs no recipe: `splitter apply
  export.csv --out clean.csv` writes it, and accepting a file in the window writes output whenever the
  reading changed something. `--prepare <rule>` adds a ready-made rule for one run.
- `splitter inspect` lists the rules with the cells they change per column, what looks off in the file
  (converted text, unreadable characters, hidden characters, extra spaces, a quote that never closes,
  extra fields, a repeated header) with the setting or rule that repairs it or advice, and the
  characters beyond letters, digits and ASCII punctuation with their code points.
- A new reading compares each column's values before and after: columns it changed, or no longer
  reads, lose their decision and are to be checked again; the window names them.
- **Step 1: reading the file.** The window opens a file on a page of its own: encoding, delimiter,
  quotes, header row (also by a click on a row number) and the leave-out switches; the preparation
  rules, switched on and off, moved, edited and removed; the whole file as read, scrolled however long
  it is, with changed cells tinted, marks beside the scroll bar, **Change n of m** (F3), **Only rows
  with changes**, the cell before and after, and the original (F4); what looks off, each with **Show**
  and the setting or rule that repairs it. **+ Rule** opens an editor whose counts per column follow
  every keystroke while the preview marks what it would change; **Characters…** lists every unusual
  character with its code point and **Replace…**. **Read like this, continue to 2** (Enter) keeps the
  reading, for the folder when it is the folder's first. A later file of the folder passes straight to
  its columns unless something breaks its reading or no accepted file has its columns; step 1 in the
  rail goes back to the page, and a dialog names the decided columns a new reading would undo.
- A title row without delimiters no longer hides behind "more fields than the header": the finding
  offers to read the column names from the row further down.
- **Preparation from the other steps.** Extra spaces in a column are cleaned with **Clean up with a
  rule**, a `collapse_spaces` rule for the column in the reading, so the column is clean in the output
  too, kept or split. **Prepare this column…** in the review adds a rule for the column and goes on with
  the prepared values; accepted steps stay. A recipe records how its file was read (`[input.reading]`)
  and the rules that prepared its column (`prepared_with`); used where the reading lacks one of them,
  it warns and the window offers **Add for this column**. Outside a project, `splitter apply --recipe`
  reads files as the recipe remembers. A later file of a folder names the characters the folder's
  accepted files did not have, with a link to step 1.
- `splitter check` names the files of a folder that the folder's reading no longer reads as a table:
  *cannot be read* with the reason (such as a title above the table), or *the reading does not fit* with
  the findings, instead of stopping at the first such file.
- The decision log gains `reading_confirmed` (schema 5) with the cells each rule changed and the
  columns to check again. Reports (version 3) gain `reading` with the rules and their counts, and
  count their rows without a recipe.

### Fixes

- A file whose first row ends in empty columns (`ID;Beschreibung;;`, as spreadsheets often save it) was
  rejected with "a column name occurs more than once" for the column `''`. Columns without a name that
  are empty in every row are now left out, also from the split file, and the file header says how
  many. Several columns without
  a name that do hold values give an error that names their positions.
- A title above the table (`Artikelexport Dezember;;;;`, an export date, an empty row) made the first
  row look like a header with many unnamed columns. splitter now names the row that looks like the
  header and reads from it when asked (see above); the rows above are left out, also from the split
  file, and the file header says how many.
- **Ignore as noise** on a category proposal (`Notebook | Ultrabook | …`) failed with "the recipe is not
  valid"; the category is now removed from the leftover text, only with the values kept in **Refine**.

### Tests

- The review must promise what `apply` writes: coverage, values and residual of scripted reviews of the
  demo files, and every character of a cell in a column, the residual or a separator.
- A subset of the Pollock benchmark (MIT) is scored in CI for delimiter, header row and column count.
- 300 generated tables (delimiters, quoting, line ends, byte order marks, encodings, titles, ragged and
  empty rows) must read back as generated, line numbers included.
- The window's main paths run headless; both languages' texts are checked for counts before plurals.
- A weekly workflow runs the performance checks and keeps their timings.

## 0.5.0

### Judging a column before splitting it

- A rail at the left of every screen shows the three steps **1 File**, **2 Column**, **3 Values** and leads
  back to a step already reached.
- The column check reads every row of each column in the background and shows the values next to one view
  at a time: shapes, distribution of amounts, position in the file, frequent values, characters, parts,
  spellings and length. Clicking a bar or block shows only those rows.
- Eight generic rules (rare shapes, zero amounts, recurring parts, same as another column, spelling
  variants, extra spaces, brackets at the end, placeholders) make suggestions with an answer already set.
  A column with suggestions is listed under *To check*, the others under *Looks fine*.
- Changes chosen there arrive in the review at the top of the list, marked *from the column check*. Where
  the change removes text, **Ignore as noise** is the highlighted button.
- **Expect these shapes in the next files too**: a kept column of a folder's next file goes back to
  *To check*, marked *look again*, when its shapes change; `splitter check` names the new shapes
  (warning `unexpected_shapes`).
- `splitter profile <CSV> --column NAME` prints the views and suggestions as text.
- New recipe setting `clean_spaces` (set by the *Clean up spaces* answer).
- The decision log records how suggestions were answered (`suggestion_answered`, log schema 4), with
  values as the `[log] values` setting allows.

### Other changes

- The start card has one path field for a file or a folder, then **Open**.
- The review's preview shows the leftover text as it will be after accepting the current proposal.
- Excel's "Unicode text" (UTF-16 with a byte order mark) is read; the output stays UTF-8.
- Rows with more fields than the header are a warning (`extra_fields`); rows with fewer are counted in
  `inspect`, the report and the GUI.
- Two output columns taking the same text from a cell are a warning (`overlapping_claims`) and are noted
  on the proposal in the review.
- When a folder's next file takes over the checks, a different delimiter or encoding alone no longer
  sends a column back for review.
- Every file is written next to its place and moved there when complete, so a crash or a failed run
  keeps the previous recipe, checklist or output.
- Loading a large file needs about half the memory; the review keeps less in memory over many decisions.

### Fixes

- Columns whose names differ only in punctuation (`A B`, `A_B`) could get the same recipe file name, and
  one recipe overwrote the other. A clashing name is now numbered (`_2`, `_3`, …).
- A decision whose log entry could not be written left the review out of step with the recipe; the
  decision is now taken back.
- Rows a column-check suggestion pointed at were counted twice in the review's statistics.
- Numeric ranges set in the review read numbers in the notation of the values (`1.299` as 1299 in a
  German column).

### Output changes for existing recipes

- A value found twice in one cell (`16GB / 16GB`) is that value, no longer `ambiguous` and empty;
  `on_multiple = "join"` no longer repeats a value.
- Recipes with `has_header = false` are rejected as invalid. The setting was ignored before.
- Reports have `report_version` 2: each warning is an object with a stable `kind`, its figures and a
  `message`, instead of a sentence.
- Ranges saved before keep their old reading of numbers; recipes without `clean_spaces` read cells as
  before.

### Building and releasing

- Releases carry `THIRD_PARTY_LICENSES` in every archive and stop early when the tag does not match the
  version; their notes come from this file.
- CI builds core and CLI with Rust 1.85 and the GUI with Rust 1.95, and checks the dependencies'
  licences with `cargo deny`.
