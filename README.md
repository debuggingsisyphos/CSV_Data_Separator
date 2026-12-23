# splitter

Split a messy CSV text column into clean columns.

Data providers often cram several pieces of information into one free-text column, for example
product names like `Intel Core i7-12700K, 12C/20T, 3,60GHz, boxed`. `splitter` analyses the whole
column, proposes new columns one at a time ("a number followed by GHz"), and lets you accept or
decline each proposal. Accepted proposals are saved as a human-readable recipe that can be re-applied
to the next delivery without any interaction. The original column is always kept, and whatever text
no rule covers ends up in a residual column.

The tool is domain-agnostic: it has no built-in knowledge about products or any other domain.

## Install

Download the archive for your system from the
[Releases page](https://github.com/debuggingsisyphos/CSV_Data_Separator/releases) (Linux x86_64 or
Windows x86_64), unpack it and put `splitter` (`splitter.exe` on Windows) into a
folder on your `PATH`. The archive also contains `splitter-gui`, the graphical version of the review (see
[The graphical interface](#the-graphical-interface)). `SHA256SUMS.txt` lists the checksums of the archives.

- **Windows:** SmartScreen may warn about an unknown publisher; choose "More info" and "Run anyway".

Or build it from source (the only way on macOS, where it is not tested) with a current stable Rust toolchain (<https://rustup.rs>) and git 2.42 or newer.
The repository uses SHA-256 object ids, which `cargo install --git` cannot fetch, so clone it first and
install from the clone:

```bash
git clone https://github.com/debuggingsisyphos/CSV_Data_Separator
```

```bash
cd CSV_Data_Separator
```

```bash
cargo install --locked --path crates/splitter-cli
```

```bash
cargo install --locked --path crates/splitter-gui
```

Both land in `~/.cargo/bin`, which rustup puts on your `PATH`. To update later, run `git pull` in the
clone and the two install commands again.

## Quickstart

Create a project folder. It holds the recipes, gold files for tests, the decision logs and the outputs, and
can be versioned with git.

```bash
splitter init my-supplier
```

```bash
cd my-supplier
```

Look at the file first: detected encoding and delimiter, fill rate per column, sample values and the most
frequent tokens of a column. Rows with more fields than the header (often a delimiter inside a value that is
not in quotes) and rows with fewer fields are counted, with their line numbers. Extra fields are not written
by `apply`, so they are a warning there; missing fields are read as empty and are only reported.

```bash
splitter inspect ../delivery.csv --column Bezeichnung
```

Judge a column before splitting it. `profile` reads every row of the column and prints the views the
graphical column check shows (shapes, amounts, position of rare rows, frequent values, characters, parts,
spellings, lengths) and the suggestions, each with the rule that found it and what it would add to which step:

```bash
splitter profile ../delivery.csv --column Bezeichnung
```

```
Suggestions
  ! a number, 7 digits equals column 'Artikelnummer' of the same row  (100.0 % of rows)
      e.g. Workstation 15,6 Zoll 32GB RAM 256GB SSD Win11 Home 4960229 · …
      rule: same_as_other_column · see Parts · possible: leave out of the leftover text in step 3
```

Review proposals for the column. The recipe is saved after every decision, so you can stop at any time and
continue later with the same command. Without `--name` the recipe is named after the file, or after the
file and the column when that name is taken by a recipe for another column, then numbered (`_2`, `_3`, …).

```bash
splitter review ../delivery.csv --column Bezeichnung --key-column Artikelnummer --name supplier
```

Apply the recipe to this or the next delivery. The output goes to `out/` together with a JSON report.

```bash
splitter apply ../delivery.csv --recipe recipes/supplier.toml --status-column --bom
```

When several columns of a file are split, give one recipe per column. They write one file in which each
column's new columns follow it, with one report covering all recipes:

```bash
splitter apply ../delivery.csv --recipe recipes/supplier.toml --recipe recipes/supplier_Zubehoer.toml
```

A folder that was worked through in `splitter-gui` (see *Working through a folder*) can be watched from
the command line or a scheduled job. `check` lists every file: accepted, in progress, *cannot be read*
or *the reading does not fit* (with the findings) when the reading kept for it or its folder no longer
reads it as a table, new with columns no accepted file has, or *ready to accept* when the recipes of an accepted file with the same columns (or of
the file itself, if it changed) run over it without warnings; otherwise it names the columns to review. It
exits with code 1 while any file is not accepted. `apply` on a folder writes the output of every accepted,
unchanged file again, with the recipes of its checks (`--strict`, `--bom` and `--status-column` apply).

```bash
splitter check exports/
splitter apply exports/ --strict
```

Check a recipe against a hand-made gold file: the original column plus one column per output column with
the expected values (flags as 1/0, empty where no value is expected). The command reports the accuracy per
column and the share of rows that are fully right, lists the mismatches, and exits with code 1 below
`--min-row-accuracy` (default 0.9).

```bash
splitter test --recipe recipes/supplier.toml --gold tests/supplier.csv
```

Try it on the synthetic demo data in [`examples/demo`](examples/demo), e.g.
`splitter review examples/demo/notebooks_de.csv --column Bezeichnung --recipe notebooks.toml`.

## The review screen

```
Proposal · 11 open · VALUE · shape    coverage 100.0 % · unique 100.0 % · 7 distinct · 0 ambiguous
Pattern   [number] C
Regex     (?i)\b{start-half}(\d+(?:[.,]\d+)*)\s?C\b{end-half}
Top       8 (29) · 16 (27) · 10 (26) · 4 (25) · 24 (20) · 12 (18)
Examples
  Intel Core i3-13400F, 4C/8T, 4,50GHz, boxed ohne Kühler  →  4
Residual  100.0 % of rows non-empty → 100.0 % if accepted
```

The matched text is highlighted in each example. Single keys decide:

| Key | Action |
|---|---|
| `a` | accept: asks for the column name, the suggested one filled in (Enter takes it) |
| `i` | ignore: the matched text is noise and is removed from the residual |
| `x` | hard decline: never propose this again for this recipe |
| `d` | soft decline: hide it for the rest of this session |
| `s` | skip: no decision, move it to the end of the queue |
| `e` | edit the regex (with live statistics before you confirm) |
| `t` | change the type: value, yes/no or noise; the value settings come back when you switch back |
| `l` | choose what the rule reads: the whole cell or a column another rule extracted |
| `c` | search an extracted column for rules of its own, or stop searching it |
| `m` | add a step with your own regex |
| `n` | switch to an alternative pattern for the same text |
| `w` | set an *unless* pattern: matches overlapping it are dropped (`ohne Kühler`) |
| `v` | choose which values of a category to keep |
| `g` | set a numeric range, e.g. RAM 2–128 so that `512GB` goes to the storage column |
| `o` | choose what happens with several values in one cell: none (default), first, last, join |
| `z` | discard your edits of the current proposal |
| `p` | preview table: original, accepted columns, the proposal (dimmed) and the residual as it will be after accepting |
| `u` | undo the last decision |
| `r` | name the residual as a column |
| `q` | quit and save |

When everything except one field has been extracted, the review notices that the residual looks like a
single field (for example the model name) and offers to name it. Where the data has clear delimiters, a
manual regex between two anchors does the same, e.g. everything after the brand up to the first comma:
`(?i)(?:Lenovo|HP|Dell)\s+([^,]+)`.

When standard input is not a terminal, the review reads one key or answer per line, so a session can be
scripted.

## The graphical interface

`splitter-gui` does the same review in a window. Start it, choose a CSV file and press **Open** (or
Enter); the file opens as read (step 1), and once the reading is confirmed its columns appear as a to-do
list.

- New to it? **Practise with example data** on the start screen opens a short guided review of the bundled
  processor list in a temporary folder. A strip at the top gives one task at a time (accept, rename,
  filter the preview, decline, undo, look at a step, open the Test tab), and each is ticked off when you
  do it. None of your files are touched.
- **Three steps.** A narrow rail at the left of every screen shows where you are: **1 File**, **2 Column**,
  **3 Values**, with the names of the file and column filled in. A step already reached can be clicked to
  go back. In a narrow window the rail shrinks to its numbers.
- **The step bar.** Along the bottom of every screen, always in the same place: the way back on the left
  (also Alt+↑), the way on at the right, filled and taking Enter when it is the recommended move, at
  most one other choice beside it, and between them a sentence on where things stand (shortened in a
  narrow window, in full on hover). The way on opens the path on the start card; in a folder it creates
  the project, then opens the selected file; on a column it leaves the column as it is or continues to
  step 3, then goes to the next column and finally accepts the file; in the review it finishes the
  column. The way back leads from the review to the columns, from a file to its folder, and from a
  folder or a single file to the start card, which keeps the path in its field. The header above only
  says what is open.
- **Reading the file (step 1).** On the left: encoding and delimiter (detected unless chosen; a delimiter
  the file does not clearly use reads *assumed*), whether
  quotes mark fields, the header row (◂ ▸, or a click on a row number in the preview) and the switches that
  leave out empty rows, empty columns without a name and rows with more fields than the header (counted,
  their lines listed); below them the preparation rules, which can be
  switched off (their undo), edited, moved and removed. **+ Rule** opens an editor (text or a regular
  expression, replaced by text or nothing, *Only whole cells*, all columns with exceptions or only some)
  whose counts per column follow the typing once it pauses while the preview marks what it would change;
  **+ Ready-made** adds a repair; **Characters…** lists every unusual character with its code point and
  where it occurs, with **Replace…**.
  - In the centre is the whole file as read, rows above the header and left out greyed, changed cells
    tinted and marked beside the scroll bar. **Change n of m** with ‹ › (F3, Shift+F3) jumps from change
    to change, **Only rows with changes** filters, the strip below shows the chosen cell before → after,
    and **Original** (F4) shows the cells without the rules.
  - **What looks off** lists the findings with **Show** (only those rows) and the setting or rule that
    repairs them, or advice. **Read like this, continue to 2** (Enter) keeps the reading; outside a
    project it is kept while the window is open.
  - In a folder, the first confirmed reading becomes the folder's, and follows your changes until a second
    file is worked on. A later file passes straight to its
    columns unless something breaks its reading (or its header does not read) or no accepted file has its
    columns. **1 File** in the rail opens the page again; when a new reading would change the values of
    decided columns, a dialog names them first.
- **The column check (step 2).** When a file opens, each column is read over all its rows in the
  background; the list shows "…" until a column is ready. A column with suggestions is listed under
  **To check** with their number; the others are folded under **Looks fine** and kept together with
  **Keep all as they are**. The tick beside a column leaves it as it is without opening it; the arrow
  beside a done one is **Reopen**. Kept and split columns move to **Done**; **Reopen** takes a
  decision back; a split column is in progress again and keeps its rules.
  - In the middle are the column's values, all rows with their numbers (`·` marks a space that is easy to
    miss). Beside them is one view at a time; ← and → page through them: **Shapes** (digit runs as 9,
    letter runs as a), **Distribution of amounts** (German or English notation, with currency symbols),
    **Position in the file**, **Frequent values**, **Characters**, **Parts**, **Spellings** and **Length**.
    Views with findings come first and have an orange dot. Clicking a bar or a block shows only those rows;
    Esc or **Show all rows ×** shows all again.
  - Below are the **Suggestions** with their number, also on kept and split columns and also when there
    are none. Each says what was found, with examples (rare shapes, zero amounts, same as another column,
    spelling variants, extra spaces, brackets at the end, placeholders), and asks one question: what to
    add, and to which step. Nothing is chosen beforehand, and nothing changes until you click **Add**.
    The rules count structure and notation only and know nothing about what a column means; at most six
    are shown, the weaker ones are counted.
  - **Add** takes effect at once and is saved. The suggestion then says what was added, with **Undo** in
    the same place, also when you open the file again. Your CSV file is never changed.

    | Suggestion | Added to |
    |---|---|
    | extra spaces, placeholders, zero amounts, spelling variants | step 1, as a preparation for this column only: the cells are changed before anything is split |
    | rare shapes, brackets at the end | step 3, as a rule that writes a column of its own |
    | same as another column | step 3, as a rule that leaves the text out of the leftover text; the original column keeps it |

    The preparation of step 1 always runs before the splitting of step 3. Decided columns whose values it
    changes are named and wait to be checked again.
  - A column whose values pack several parts is listed as **can be split**, and the bar offers **Continue
    to 3: split values** (Enter), with **Do not split, next column** (K) beside it. For any other column
    it offers **Leave as is, next column** (Enter or K), with **Expect these shapes in the next files
    too** ticked below the suggestions (see *Working through a folder*) and **Split anyway…** beside it.
  - A recipe made on cells prepared by rules this file's reading lacks names them, with **Add for this
    column**. In a folder, the header names characters the accepted files did not have, with **Look at
    reading**.
- The review opens with the column's recipe: the file's own (`<file>.toml`, or
  `<file>_<column>.toml` when the first name is taken by a recipe for another column), another recipe
  for the same column in the project or folder, or one of your choice (**Open…**, **New as…**, under
  **Another recipe…** in the review's header). The **Key column**, which
  names the rows in reports, is chosen in step 1 and saved with the reading. In the
  review, **‹ Back to columns** leaves the column in progress, and **Column done, next column** saves
  the recipe, marks the column as split and goes on with the next one. It takes Enter once no
  suggestion is open; while one is open, Enter accepts the suggestion. In the practice the bar offers
  **End practice**.
- In a project the decisions are saved in `checks.toml` and logged, so the list looks the same the next
  time you open the file. Without a project they last until the file is closed; **Create project…** in
  the header keeps them.
- When every column is checked, **Accept file** writes the split file to `out/`, named after the file,
  and marks the file as accepted. A file whose columns are all kept is accepted without writing
  anything.
- From the command line, `splitter-gui delivery.csv` opens the file, and naming a column or recipe starts
  its review right away: `splitter-gui delivery.csv --column Bezeichnung` (also `--recipe FILE` or
  `--name NAME`).
- The start card takes a CSV file or a folder: type or paste its path, pick it with **Choose file…** or
  **Choose folder…**, or drop it onto the window. The step bar says what the path is (a file, a folder,
  or nothing); **Open** (or Enter) starts with it.
- The choose buttons open your system's file dialog. On Linux that needs the desktop's file chooser
  (`xdg-desktop-portal`) or `zenity`; without either, splitter says so, and typing the path still works.
- The interface starts in the computer's language when it has it, else in English. **Language** on the
  start card switches it and keeps the choice in `settings.toml` in your settings folder
  (`%APPDATA%\splitter`, `~/Library/Application Support/splitter`, `~/.config/splitter`);
  `--language de` sets it for one run. English and German are available. Files keep their English keys
  (`not_mentioned`, `keep`), so recipes and reports work the same whatever the interface shows.
- The window is light or dark like the computer. **Appearance** (**Darstellung**) beside **Language**
  chooses **Light**, **Dark** or **Like the system** and keeps the choice in the same `settings.toml`.
- When something goes wrong, a card says what happened, where and what to do, with buttons for the fixes
  it can carry out (**Try again**, **Other file…**, **Read repaired**); **Details** has the error code and
  **Copy details** for a search or a bug report. A failed recipe save keeps the recipe and the review
  open. Should splitter itself crash, the window says so instead of closing and writes
  `crash-report.txt` to the settings folder.

### Working through a folder

- A folder opened from the start card (or with `splitter-gui exports/`) lists the CSV files directly in the folder, without gold files. A folder is checked inside a project;
  if there is none, **Create project in this folder** makes one.
- Each file is *new*, *in progress*, *accepted* or *changed* (accepted, but its content changed since).
  **Continue to 2: check columns** opens the selected file; an accepted one can be looked at again
  (**Look at it again**). The header shows where the file is in the folder (`exports (2/4 files) ›
  maerz.csv`).
- In a folder, **Accept and open the next file** goes straight on to the next file still to check. When
  every file is accepted, the folder shows how many files were accepted, columns kept and split, and rows
  written.
- A new file with the same columns as an accepted one takes over its checks. Its recipes are first run
  over the whole file without writing anything; a column whose recipe raises warnings (lower coverage
  than when the rule was made, rows needing attention) is left in progress for a review, and the others
  are done, so a clean file only needs to be accepted. A column kept with **Expect these shapes in the
  next files too** goes back to **To check**, marked *look again*, when the new file shows other shapes
  in more than a few rows; the status line names the shapes. `splitter check` gives the same reasons.

- The project is found from the folder of the CSV file upwards. Without a project the recipe is saved as a
  single file next to the CSV and no decisions are logged.
- The review works like a to-do list. On the left are the program's suggestions (**To do**), the strongest
  first and weaker ones folded away; suggestions found after your last decision are marked *new*. Click
  one to work on it, or just take them in order. Each is completed by accepting it (possibly after
  refining it), ignoring it as noise or declining it, and then moves to **Done**, which is also the
  recipe: click a step to see its rule or remove it. When the leftover text looks like one field, "Name
  the leftover column" appears as a task of its own.
- The **Progress** bar shows how much of the text (letters and digits) is already in columns, and how
  much it would be after accepting the current suggestion.
- At the top is the current suggestion with rings for its coverage (the rows that get a value as the
  split file will have it) and uniqueness, its most frequent values and the decision bar; in the centre
  every row of the column, to scroll through. In the original text the suggestion's match is highlighted
  and underlined, and what the recipe already takes is shaded and in italics. The filters show only rows
  **without a match**, rows **needing attention** (several values, out of range) or corrected typos, with
  their counts over all rows; where several values leave a field empty, it says *ambiguous*. Beside the
  table, **Values of the rule** lists what the suggestion writes, most frequent first; a click shows
  those rows. Suggestions are found and measured on a sample of up to 20,000 rows; the counts of the
  filters and the values are over the whole column, counted in the background.
- A click on a column name sorts the table, in this step and in step 1: ascending, descending, then the
  order of the file again. Empty cells come last, and the order stays while you go through the suggestions.
  The output always keeps the order of the file.
- **Type** above the name says what the rule writes: **value**, **yes/no** or **noise**. A suggestion
  starts with the type it was found as, and any type can be chosen; the accept button says what happens
  (**Accept as yes/no column**, **Remove as noise**), and noise needs no name. Switching back to a value
  brings back its range and other settings.
- **Reads from** beside the type appears once the recipe has a value column. A rule can read the whole
  cell, or only the text another rule writes into its column. This helps where the useful text sits
  between a fixed beginning and a fixed end: extract that block first (`description: (.*?) end`), then
  read weight, material and so on from the block, where the noise around it cannot match. Coverage then
  counts only the rows in which the block is filled, and the preview shows the block in place of the
  original. While you edit a rule that others read, the review says how many of their values change.
- **Search within** beside a column of several words in **Done** (or in its details for any value column)
  suggests rules for that column's text, listed under its name. **Left in …** below names the text of
  the column no rule reads yet. Removing a column others read asks first and removes them with it; one
  Undo brings all of them back.
- The column name is pre-filled where the suggestion gives one (a unit such as `GB`, a neighbouring word
  such as `RAM_GB`, or the word of a yes/no column); names already in use are flagged next to the field.
  Press Enter (or **Accept**), or choose **Ignore as noise**, **Skip**, **Not now** (soft decline) or
  **Never propose…** (hard decline, asks first). Outside a text field the keys are the same as in the
  terminal: A accept, I ignore, S skip, D not now, X never, U undo (also Ctrl+Z). After each decision a
  short message offers **Undo**.
- **Prepare this column…** at the top right opens the rule editor of step 1 for the column, with the cells
  it would change counted as you type. Adding the rule reads the file again; the review goes on with the
  prepared values, and the steps accepted so far stay.
- Rules added in the column check (step 2) are already in the list of finished steps.
- **Refine the rule** (closed by default) holds the settings that fit the rule: the vocabulary of a
  category, the range of a number, several values, the missing value and an unless-pattern. The raw regex
  is under **Regex (advanced)**; a changed regex shows its statistics before you use it.
  Deleting words of a category there, or adding some with `|`, keeps it a word list that corrects typos;
  any other change makes it a plain regex, and the review says so first.
- Every regex field colors its components: brackets by depth, the pair at the cursor underlined, a bracket
  without a partner in red. Rest the pointer on a component: it is highlighted, for a bracket up to its
  partner, and a box below it says what it does.
- **Own rule** at the top right opens an empty rule in the same place, with the cursor in its regex: the
  same type, refinements, whole-column preview and value list as a suggestion; **Close** (Esc) leaves it.
  In the list of done steps, **Edit** opens an accepted rule the same way; accepting it changes the step
  in its place in the recipe, and Undo brings the old one back.
- **Test** and **Apply** are tabs next to **Review** and do what `splitter test` and `splitter apply` do.
  Outside a project the output and the recipe go next to the file (`<file>_split.csv`); the box
  **For Excel: write a byte order mark (BOM)** is ticked for German settings, so that Excel shows umlauts.
- **Write split file…** on the file's column list writes one file in which every column that is done is
  split with its recipe, like `splitter apply` with several `--recipe`. Columns still in progress are
  named and left as they are.
- Explanations, full paths and long cell values are shown when hovering. The window follows the system's
  light or dark setting.
- The recipe is saved after every decision. Leaving the review (or closing the window) also closes the
  decision log.

## Recipes

A recipe is a TOML file with one step per output column. Every step is a regex over the original cell, or
over the value column named in its `source` (such a recipe has `format_version = 2`, which versions before 0.7.0
refuse),
optionally with an `unless` exclusion, a `values` list, a `range`, `on_multiple`, `missing_value` and
normalization operations (`trim`, `lowercase`, `uppercase`, `replace`, `regex_replace`, `map`). See
[`examples/demo/recipes/notebooks.toml`](examples/demo/recipes/notebooks.toml) and
[docs/DESIGN.md](docs/DESIGN.md#recipe).

Each field gets a status: `matched`, `not_mentioned`, `ambiguous`, `out_of_range`, `unrecognized?`
(the field is empty but text of its shape remains in the residual), `unmapped`, `corrected` or `source_empty`
(the column the rule reads is empty in that row). `apply`
counts them in the report, and `--status-column` adds a column listing the problems and corrections per
row, so you can filter the rows that need attention in a spreadsheet. A field is `ambiguous` only when the
text names several *different* values; the same value twice (`16GB / 16GB`) is simply that value.

**Typos.** Category steps proposed by splitter also take misspellings of their values (`typos = "auto"`):
`Lenvo` becomes `Lenovo`, `Kuehler` becomes `Kühler`. Short words (under 5 letters) and words with digits
must match exactly; words of 5 to 8 letters may differ by one edit, longer ones by two; a word as close
to two values is left alone. Corrected fields get the status `corrected`. In the review, **Refine
proposal** lists the corrections; untick one that is no typo (it goes to `not_typo`), the ticked ones
are kept as `aliases`. Recipes made before keep `typos` off, so their output does not change.

`clean_spaces = true` in `[input]` turns runs of spaces into one and trims each cell before the steps see
it; recipes that have it keep working. New recipes leave this to the reading: the column check's
**Clean up with a rule** adds a `collapse_spaces` rule for the column, which also cleans it in the output.
A recipe records how its file was read (`[input.reading]`, used by `apply --recipe` outside a project) and
the rules that prepared its column (`prepared_with`, for information). Applied where the reading lacks one
of them, the report warns, and the window offers to add them for the column.

Files are written next to their place and moved there only when complete: a crash or a failed run keeps
the previous recipe, checklist or split file and leaves no half-written file.

**Exit codes:** 0 = OK, 1 = error, 2 = finished with warnings (only with `--strict`).

The report (`.report.json`) lists each warning with a stable `kind` (for example `drift`, `extra_fields`,
`dialect_mismatch`, `overlapping_claims`), its figures and a message, so scripts can tell them apart. Two
columns that take the same text from a cell (for example `16GB` as RAM and as storage) are named there with
example rows, and the review notes it on the proposal ("takes the same text as column RAM in 37 rows"). When a folder's next file
takes over the checks, a different delimiter or encoding alone does not send a column back for review.

Errors say what happened, where, and what to do, the way the Rust compiler does:
```
error[file_syntax]: the file has a syntax error
  --> recipes/notebooks.toml:3:5
  = cause: extra `=`, expected nothing
  = help: correct the file at that position, or restore it from a backup
```

A file whose umlauts read `Ã¤` was converted twice (often opened as windows-1252 and saved as UTF-8 again).
splitter warns about it; `--encoding utf-8-twice` reads it repaired.

When the first row cannot name the columns, as with a title above the table, splitter stops and proposes the
row that looks like the header:
```
error[title_above_header]: rows 1–3 look like a title above the table; the header looks like row 4
  = help: read the header from row 4 (`--header-row 4`)
```
`--header-row N` reads the column names from row N and leaves the rows above out; `--no-quotes` reads `"` as a
plain character, for files whose values hold inches (`27"`) without quoting their fields. Empty rows are left
out and counted; `--leave-out-extra-fields` leaves out rows with more fields than the header, counts them
and lists their lines in the report. In a project, how a file is read is kept in `checks.toml` (`[files."<file>".reading]`, or
`[folders."<folder>".reading]` for all files of a folder): the window keeps it when you confirm the reading
in step 1, and every command reads the file that way; flags given on the command line win for that run.

A reading can also prepare the cells before anything else sees them, with rules written like a recipe's
`normalize` operations and run in their order:
```toml
[[folders."exporte".reading.prepare]]
op = "non_breaking_spaces"            # also invisible_characters, control_characters, collapse_spaces, trim

[[folders."exporte".reading.prepare]]
op = "replace"
from = "n/a"
to = ""
whole_cell = true                     # only cells that are exactly "n/a"
columns = ["Hersteller"]              # or except = [...]; without either, all columns
```
Every step and the output read the prepared cells. `splitter inspect` lists the rules with the cells they
change, what looks off in the file with the rule or setting that repairs it, and the unusual characters with
their code points; `--prepare non-breaking-spaces` (repeatable) adds a ready-made rule for one run, and
`splitter apply export.csv --out clean.csv` writes the file as read and prepared without splitting anything.
When a new reading changes a column's values, what was decided about that column is undone so it gets
checked again.

Excel's "Unicode text" export (UTF-16 with a byte order mark, tab-separated) is recognized and read
(`utf-16le`, `utf-16be`); the output is always UTF-8.

## Decision log

Every review session writes `log/<time>_<user>_<session>.jsonl` with the proposals shown and every
decision, including the statistics that led to it. This is training data for a later ranking model. Set
`[log] values = "hashed"` or `"none"` in `project.toml` to keep cell contents out of the logs, or
`enabled = false` to switch logging off. The column check logs a suggestion
(`suggestion_answered`) when it is added, and the ones left when a column is kept or opened for splitting;
their example values follow the same setting.

## Development

The workspace has three crates: `splitter-core` (all logic, no I/O beyond reading and writing files),
`splitter-cli` (the `splitter` binary) and `splitter-gui` (the `splitter-gui` binary, built with egui; it
needs Rust 1.95 or newer). The design and the decisions taken while implementing it are in
[docs/DESIGN.md](docs/DESIGN.md).

```bash
cargo test --workspace
```

Pushing a tag `vX.Y.Z` builds the binaries and publishes them as a GitHub release; the release stops
early when the tag does not match the version in `Cargo.toml` or when [CHANGELOG.md](CHANGELOG.md) has no
section for that version. The notes are that section and those of the versions since the last tag. Each archive carries `THIRD_PARTY_LICENSES`
next to `LICENSE`. CI also builds core and CLI with Rust 1.85 and the GUI with 1.95, and checks the
dependencies' licences against `deny.toml` (`cargo deny check licenses`).

The performance checks generate 100 000 rows for the review and `apply` (first proposal < 3 s,
recomputation after a decision < 0.5 s, `apply` with 10 steps < 3 s) and 200 000 rows for reading the file
in step 1 (the rows < 2 s, changes, findings and characters < 3 s, a rule's live count < 1 s, adding a rule
in a project < 2 s):

```bash
cargo test --release -p splitter-core --test evaluation_and_performance -- --ignored --nocapture
```

A weekly workflow runs them and keeps their timings. `cargo test` also reads 36 files of the
[Pollock](https://github.com/HPI-Information-Systems/Pollock) benchmark (MIT, in
`crates/splitter-core/tests/data/pollock`) and 300 generated tables; to score the whole benchmark, point
`SPLITTER_POLLOCK` at its `polluted_files` folder:

```bash
SPLITTER_POLLOCK=../Pollock/polluted_files cargo test --release -p splitter-core --test benchmark -- --nocapture
```

## License

MIT
