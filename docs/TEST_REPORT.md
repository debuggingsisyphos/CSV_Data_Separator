# Test report: splitter 0.5.0

Tested on 17 December 2026, on `main` at 448504a, plus the fix for T-03, committed together with this report.

The tests used:
- the release builds of the `splitter` CLI and of `splitter-gui`. The GUI ran under Xvfb in German and English, at 1360 × 900 and 960 × 640.
- public data, kept locally and not committed:
  - the Northwind `products` and `customers` tables;
  - Library Carpentry DOAJ;
  - Raha/Baran (`beers`, `hospital`, `flights`, `rayyan`, `movies_1`);
  - Febrl 4a, the Kaggle laptop prices, AdventureWorks `Product`, Abt-Buy, Titanic, the dedupe Chicago file and Auto MPG;
  - rust-csv `uspop-latin1` and `strange`, and messytables UTF-16 and BOM files;
  - all **2,290 Pollock polluted files** and **csv-spectrum**.
- 27 hand-made edge-case files.
- a generated file of **1,000,000 rows (60 MB)**.

## Summary

The tests found no crash, panic or hang: not on the 2,290 Pollock files, nor on the edge cases, nor on 1,000,000 rows. Error messages for broken files are mostly clear and come with a remedy. The review is fast on large files because it works on a sample. The German interface is consistent.

The problems are in the parts a user cannot see:

1. **Delimiter detection falls back to `;` silently.** One irregular row among the first 100 disqualifies the right delimiter. 2,051 of 2,288 Pollock comma files came out as a single `;` column. The window then labels that choice "erkannt" (detected) and recommends going on (T-01, T-02).
2. **The review and `apply` disagree on the very file the recipe was made from.**
   - Coverage was 98.7 % in the review and 27.3 % in `apply`.
   - `apply` warned of drift that never happened.
   - Text claimed by an ambiguous step disappears from both the new column and the residual. A row can then look almost fully explained while its value is empty (T-04 to T-06).
3. **Line numbers in every finding were one too low in CR LF files**, which is what Windows and Excel write. This is now fixed, with a regression test (T-03).
4. **Unsafe defaults when writing.**
   - `apply --out` accepts the input file as the output.
   - Outside a project, the output and the recipe land in the program's working directory, not next to the file.
   - The output has no BOM by default, so German Excel shows `MÃ¼ller` (T-07 to T-09).
5. **No guard against files that are not text.** An Excel workbook saved as `.csv` is read as a one-column table of ZIP bytes (T-10).

## Findings

Severity:
- **High**: wrong results, or data the user cannot trust, without warning.
- **Medium**: a wrong or misleading result that is visible, or a real usability barrier.
- **Low**: polish.

### Reading the file (layer 1)

| ID | Severity | What happens | How to reproduce | Suggestion |
|---|---|---|---|---|
| T-01 | High → fixed | `CsvDialect::detect_delimiter` accepts a candidate only if **all** of the first 100 records have the same field count; otherwise it falls back to the preferred delimiter (`;` in German). Northwind `customers.csv` has 24 of 92 rows with an extra field, contains no `;` at all, and is still read as `;`, giving one column. | `splitter inspect northwind_customers.csv`; Pollock: 2,051 of 2,288 comma files read as `;` (235 right) | Score each candidate by the share of rows that agree with its most common field count (e.g. ≥ 80 %) and by how many lines contain it at all. Never pick a delimiter that does not occur. Add a finding "the file probably uses `,`" with the remedy `Delimiter(',')`. **Fixed in round A:** each candidate is scored by agreement and by the rows it splits, must split the header row and most rows, and a delimiter that does not occur is never taken. Pollock: 2,285 of 2,288 delimiters right (was 235). |
| T-02 | High → fixed | After T-01 the window shows "Trennzeichen: erkannt: ;" and the filled **So lesen, weiter zu 2** (Enter). Nothing is listed under *Was auffällt* except extra spaces in the one giant column. | Open `northwind_customers.csv` in the window | Make a one-column result in which another candidate delimiter occurs on most lines a finding that needs a look (a stop). Label a fallback as "angenommen" (assumed), not "erkannt" (detected). **Fixed in round A:** a weak choice reads "angenommen" (assumed) in the window and `(assumed …)` in `inspect`; a one-column reading another delimiter would split is a finding that needs a look, with **Mit , als Trennzeichen lesen** as its remedy. |
| T-03 | High → fixed | In CR LF files, the example line numbers of every finding and of ragged rows were one too low. The csv crate starts a record on the `\n` of the previous line end, before it counts that line. | `printf 'a;b\r\nx;y\r\nfoo  bar;z\r\n'` gave "line 2" for line 3 | Fixed: `CsvSource::line_of`, with the regression test `data_rows_know_their_line_whatever_ends_the_lines` (LF, CR LF, BOM). |
| T-10 | Medium → fixed | Files that are not text are accepted: random bytes became a windows-1252 table of 28 rows, and an `.xlsx` renamed to `.csv` became one column of ZIP bytes. | `excel.csv`, `binary.csv` in the edge set | Check magic numbers (`PK\x03\x04` → "an Excel workbook: save it as CSV"; OLE2 `D0 CF 11 E0` → old `.xls`) and the share of control characters, and stop with a problem card. **Fixed in round A:** ZIP and OLE2 starts stop with "the file is an Excel workbook, not a CSV file" and the advice to save it as CSV UTF-8; more than 5 % control bytes stops with "the file does not hold text". |
| T-11 | Medium → fixed | Mixed encodings: a UTF-8 file with one Latin-1 cell is decoded entirely as windows-1252, so every UTF-8 umlaut becomes `MÃ¼ller`. No finding mentions it. | `mixed_enc.csv` | Decode line by line when the bytes are mostly valid UTF-8; otherwise raise a finding "file mixes encodings" with the lines. **Fixed in round B:** a finding names the cells that are UTF-8 in a file read as windows-1252, with advice; decoding line by line stays deferred. |
| T-12 | Medium → fixed | Text converted twice through Latin-1 (`ß` → `Ã` + U+009F) is reported as **control characters**, whose remedy (remove them) destroys text that `--encoding utf-8-twice` could repair. Only 1 of the 2 damaged cells is counted as "converted twice". | `twice.csv` | Detect the Latin-1 variant of double conversion as well. Never offer to remove C1 controls that follow `Ã`/`Â`. **Fixed in round A:** the Latin-1 variant is recognised and repaired by `utf-8-twice`; control characters in such cells are not offered for removal. |
| T-13 | Medium → fixed | Rows with an unquoted delimiter (Northwind: "24, place Kléber") are reported correctly, but the only advice is to fix the file at its source. Users who receive exports cannot do that; the shifted columns stay. | Northwind customers with `,` | Offer a repair in layer 1: join the extra fields of those rows into a chosen column, or leave the rows out (counted and listed). **Fixed in round B:** rows with extra fields can be left out (switch, `--leave-out-extra-fields`, the finding's remedy), counted and listed. Joining fields stays deferred. |
| T-14 | Low | Excel's `sep=,` first line is not recognised: the columns become `sep=` and an unnamed one. | `excel_sep.csv` | Read `sep=X` as the delimiter and leave the line out. |
| T-15 | Low | One unnamed column with values is accepted silently with a blank name; two such columns are a hard error (`unnamed_columns`). AdventureWorks (tab-separated, **no header**) ends in that error, and nothing suggests that the file may have no header row. | `empty_header_name.csv`, `aw_product.csv` | Name unnamed columns "Spalte 6" and show a finding. When the first row looks like data (numbers, GUIDs), say "the file may have no header row". |
| T-16 | Low | An empty file says "the input has no header row". | `empty.csv` | "Die Datei ist leer." (the file is empty) |
| T-17 | Low | Backslash-escaped quotes and `#` comment lines (`strange.csv`) are read silently wrong; no finding. | rust-csv `strange.csv` | A finding for `\"` inside fields and for lines starting with `#` whose field count differs. |
| T-18 | Low | Summary rows such as `Summe;3` are not noticed in layer 1. | `total_row.csv` | A finding for a last row whose first cell is a summary word (Summe, Gesamt, Total) while the others are numbers. |
| T-33 | Medium → fixed | Found by the table generator of round C: a bare title above a comma table (`Artikelliste` alone on line 1) makes no candidate split the header row, so the file reads as one column with the delimiter merely *assumed* and no finding. | `printf 'Artikelliste\n\nNr,Bezeichnung\nA-1,Rohr\n'` | Look for the delimiter below rows it leaves whole. **Fixed in round C:** the one-column finding offers the comma when the first row it splits below such a title reads like column names; the reading with it then offers the header row. |

### Splitting (layers 2 and 3, `apply`)

| ID | Severity | What happens | How to reproduce | Suggestion |
|---|---|---|---|---|
| T-04 | High → fixed | **The review and `apply` disagree on the same file.** Proposal `[number][letters?]` on Northwind `quantityPerUnit`: the review shows coverage 98.7 % (30 ambiguous) and the preview value `24` for `24 - 12 oz bottles`. `apply` on the same file gives coverage 27.3 %, 56 ambiguous rows (empty) and the warning "coverage dropped from 0.987 to 0.273". | `splitter review northwind_products.csv --column quantityPerUnit`, accept 3 proposals, then `apply` | Count ambiguous rows as not covered in `stats.coverage` and in the proposal header. Show in the preview what `apply` will write (empty plus "mehrdeutig" (ambiguous)), not the first match. **Fixed in round A:** coverage counts the rows that get a value as `apply` writes it, measured on the whole cell; the preview shows *mehrdeutig* where several values leave the field empty. Northwind: the review's 67.5 / 36.4 / 20.8 % equal `apply`'s. |
| T-05 | High → fixed | Proposals are computed on the residual, but an accepted rule runs on the whole text, so later steps overlap earlier ones: "Menge and Einheit take the same text in 28 rows", reported only by `apply`. | as T-04 | Check overlaps at accept time and show them in the review. Or let a step exclude spans claimed by earlier steps. **The review already named shared text before accepting (Fix 10); it now counts it as `apply` does, so a step that writes nothing in a row claims nothing there.:** |
| T-06 | High → fixed | The text of an ambiguous step is removed from the residual although no value is written. `18 - 500 g pkgs.` → Menge `500`, Einheit empty, residual `-`; `24 - 12 oz bottles` → Einheit empty, residual `- oz`. The numbers are visible only in the kept source column, and the "rows with a residual" count suggests the rows are nearly explained. | as T-04, `out.csv` | Keep the text of ambiguous and out-of-range matches in the residual. Turn on the status column by default in the window. **Fixed in round A:** a step that writes no value takes no text, so the numbers stay in the residual. The status column stays a round B decision. |
| T-19 | Medium → fixed | `[number]`-like proposals on ID columns: Nummer 0…999,999 (all distinct) is shown as "Verteilung der Beträge" (distribution of amounts) with two decimals, and the suggestion "1 Beträge sind null" flags article number 0. | `big1m.csv`, step 2, Nummer | Recognise identifiers (integers, all distinct, mostly increasing) and show the identifier view, without amount suggestions. **Fixed in round D:** identifier columns (at least 20 whole numbers, all different, mostly rising) get no amount view and no amount suggestions. |
| T-20 | Low → fixed | German plural: "1 Beträge sind null". | as T-19 | Use `Counted` for this text. **Fixed in round C:** a test fails when a template puts a bare count before a plural; the texts it found count with `Counted`, verbs included. |
| T-21 | Low → fixed | Singular and plural count as spelling variants (`bottle` → `bottles`, which is grammatical in "750 cc per bottle"). | `profile northwind_products.csv --column quantityPerUnit` | Do not pair words that differ only by a plural ending (`s`, `es`, `en`, `e`), or rank them lower. **Fixed in round D:** words that differ only by a plural ending are no spelling variants. |
| T-22 | Low → fixed | The length view is noisy: laptops `Cpu` (17–37 characters, median 26) reports "much longer than usual 120". | `profile laptops.csv --column Cpu` | Use an outlier test (e.g. > Q3 + 3 × IQR) instead of a fixed factor. **Fixed in round D:** the fence was already Q3 + 3 × IQR; with most values one length the spread is zero, so a value must also be 1.5 × the median long. `Cpu`: 0. |
| T-23 | Info | Spelling variants on Raha `hospital.city` against its ground truth: precision 22/23, **recall 22/33**. It misses values with two typos (`bxrmxngham`) and short words (`boaz`, `elba`). | `profile raha_hospital.csv --column city` | Keep this as a measured regression metric (see the test strategy); only consider a distance of 2 for long words. |
| T-24 | Low → fixed | In the CLI review, accepting asks for a column name without a default, and Enter cancels the accept. A script answering with empty lines accepts nothing. The window pre-fills the name. | `printf 'a\n\n'` piped into `review` | Offer the window's suggested name; Enter accepts it. **Fixed in round D:** an empty answer takes the suggested name. |

### Writing and files

| ID | Severity | What happens | How to reproduce | Suggestion |
|---|---|---|---|---|
| T-07 | High → fixed | `apply <file> --out <same file>` replaces the input without asking. | `splitter apply g2.csv --out g2.csv` | Refuse when the output resolves to the input (canonical paths), in the CLI and in the window. **Fixed in round A:** `apply` stops with `output_is_input` when the output resolves to the file read, in the CLI and the window. |
| T-08 | Medium → fixed | Outside a project the window writes the recipe (`big1m.toml`) and the output (`./out/big1m_7a9787d2.csv`) relative to the **program's working directory**. Started from a desktop shortcut, that is the home or program folder. The hash suffix in the name puzzles users. | Open a file outside a project, apply | Default to the input file's folder (`<file>_split.csv`). Show the full path. Keep the hash only where names would collide. **Fixed in round B:** outside a project the output and recipe go next to the input, named `<file>_split.csv`; the fingerprint is added only when another input's output has the name. |
| T-09 | Medium → fixed | Output is written without a BOM by default (CLI and window). German Excel opens UTF-8 without a BOM as windows-1252, so `MÃ¼ller`. | `apply german.csv --out out.csv`; the Apply tab | Default the BOM to on for the German locale, or label the box "für Excel (BOM)". **Fixed in round B:** the window and German-locale projects write a BOM by default; the box says it is for Excel. |
| T-25 | Medium → fixed | The window's apply runs on the UI thread (`pages.rs`, `ApplyPage::run`) with no progress: about a 1 s freeze at 1,000,000 rows, longer on network drives. | `big1m.csv`, **Anwenden** | Run it on a thread like the profiles do, with a progress bar and **Abbrechen** (cancel). **Fixed in round B:** the Apply page writes on a thread with a spinner. |
| T-26 | Low → fixed | "Zeilen mit Resttext: 1000000" lacks the thousands separator used everywhere else ("1.000.000 Zeilen"). | Apply tab after a run | Format with the locale. **Fixed in round D:** the counts use the language's number format. |
| T-27 | Low → fixed | A broken `project.toml` makes `check` say "no project found" and suggest `splitter init`. `init` itself reports the syntax error correctly and changes nothing. | Append `[[[` to `project.toml`, run `check .` | Have `Workspace::locate` report a project file it cannot read instead of ignoring it. **Fixed in round D:** the syntax error is reported with its position, in the window too. |
| T-28 | Low → fixed | An invalid regex in a recipe is reported without the recipe file and step. | Break a `pattern` | Add the file path and the step id/name to the problem's location. **Fixed in round D:** the error names the step and the pattern's line and column in the recipe. |

### Interface (window)

| ID | Severity | What happens | Where | Suggestion |
|---|---|---|---|---|
| T-29 | Medium → fixed | Live rule counts start a full-file scan per keystroke with no cancellation. Typing "Webcam Logitech" on 1,000,000 rows: up to 15 extra threads, about 11 CPU-seconds, and the final count arrives 2–3 s after the last key. | `rule_editor.rs` (`ColumnCounts`) | Debounce (about 250 ms) and cancel stale counts with a shared generation counter. Count a sample first, then the whole file. **Fixed in round B:** counts start after a 300 ms pause and a newer count stops the older one. |
| T-30 | Low → fixed | The delimiter choices are bare glyphs (`;`, `,`, `\|`); the comma is hard to see; there is no custom delimiter. | Layer 1, Trennzeichen | "Semikolon ( ; )", "Komma ( , )", "Tabulator", "Senkrechter Strich ( \| )", "Anderes…" **Fixed in round D:** named delimiters; no custom delimiter, as detection compares the four. |
| T-31 | Low → fixed | The rule editor opens without the cursor in "Ersetzen"; an extra click is needed. | Layer 1, **+ Regel** | Focus the first field on open. **Fixed in round D:** the first open field is focused. |
| T-32 | Low | The preview cells have one fixed width (150 px), so long values end in "…" while short columns such as Nummer waste space. | Layer 1 preview | Size columns to content (capped), and resize by dragging. |

## Performance measured

Release builds on 4 cores.

| What | Size | Time | Peak memory |
|---|---|---|---|
| `inspect` | 1,000,000 rows, 60 MB | 2.1 s | 118 MB |
| `profile` of one column | 1,000,000 rows | 8.1 s | **892 MB** |
| Window, reading page | 1,000,000 rows | < 2 s | 207 MB |
| Window, step 2, all 4 columns profiled | 1,000,000 rows | a few seconds; the view stays responsive | 760 MB |
| Window, step 3, first proposal | 1,000,000 rows | < 1 s (sample) | 873 MB |
| Window, apply | 1,000,000 rows | about 1 s (UI frozen, T-25) | — |
| `inspect` on every Pollock file | 2,290 files | max 0.03 s per file | — |

At about 15 bytes of memory per byte of input in step 2, a 200 MB export (common for ERP dumps) would need about 3 GB. A memory budget per column profile is worth a ticket.

## What works well

- No crashes on any input tried: random bytes, NUL, 2 MB fields, 3,000 columns, unclosed quotes, CR-only line ends, UTF-16 with a BOM, emoji, directories passed as files.
- Clear problem messages with remedies (title rows, duplicate headers, syntax errors with line and column, missing columns in recipes).
- Layer-1 findings on real data are right and actionable: NBSP, double spaces, ragged rows, unclosed quotes, text converted twice.
- Proposals on product strings are good: `[number] GB + RAM` at 100 % on the generated catalog; the category proposals on Northwind containers.
- The German texts are consistent and the layouts fit at both sizes.

## Not covered in this pass

- Keyboard-only use (Tab order, focus rings, shortcuts on every screen), screen readers and high-contrast modes.
- Windows and macOS builds: file dialogs, paths with umlauts, OneDrive folders, long paths. CI runs the tests there, but nobody has used the window on them.
- Two programs on one project at the same time: the window and `splitter check` from a scheduled task writing `checks.toml`.
- Very large files beyond memory (1 GB and more) and slow network drives.
- Upgrade paths: projects, recipes and logs written by 0.3 and 0.4 opened by 0.5.

## How to improve the testing strategy

Round C built points 1 (Pollock; Raha is still open), 2, 3 (as a seeded generator rather than `proptest`, without fuzzing), 4 (headless paths with egui's own `Context`, without snapshot images), the nightly part of 5 (weekly) and the plural lint of 6; see DESIGN section 21.

**1. A data corpus with ground truth, run in CI.**
- Commit small excerpts with their licences, as the dataset report proposed.
- Add a test that runs `inspect` over the Pollock subset and compares the delimiter, header row and column count with Pollock's `parameters` files.
- Fail CI when the detection rate drops below a threshold. Today it would be 10 %, which would have found T-01 at once.
- Do the same for the Raha dirty/clean pairs: precision and recall of spelling variants (T-23), and the share of cells whose stray values are flagged.

**2. One property test: the review and `apply` agree.**
- For a recipe accepted in a scripted review, the coverage, ambiguous count and preview values of each step must equal what `apply` reports on the same file. This would have caught T-04 to T-06.
- A second invariant: every character of the source cell ends up in exactly one place, a new column, the residual or a declared ignore. Ambiguous matches must not swallow text.

**3. Property-based tests and fuzzing for the reader.**
- `proptest` generators for tables with random delimiters, quoting, line ends (LF, CR LF, CR), BOMs, encodings, preambles and ragged rows. Assert:
  - the round trip `apply` without a recipe → read gives the same cells;
  - line numbers point at the right line (T-03);
  - detection recovers the generated dialect.
- `cargo fuzz` on `CsvSource::from_bytes`, `ReadingPreview::from_bytes` and `ReadingFinding::all_in`, with the edge files as the seed corpus.

**4. Tests for the window.**
- The GUI has 13,000 lines and 22 unit tests; every check of it so far was a manual Xvfb session.
- Use `egui_kittest` (egui's harness) to drive screens headless: open a file, confirm the reading, accept a proposal, apply.
- Add snapshot images at both sizes and both languages, compared in CI with a tolerance.
- This turns the screenshots of every phase into regression tests and catches layout breaks such as the findings panel that kept its first height.

**5. Performance budgets as tests, not only as `#[ignore]`.**
- Run the ignored performance checks nightly in release mode and keep their timings and peak memory as artifacts, so a trend is visible.
- Add memory budgets (peak RSS per MB of input) for profiling.
- Add a check for the UI-thread work: no synchronous call longer than 100 ms on 200,000 rows, timed around the GUI's synchronous entry points.

**6. Error messages and texts as data.**
- Snapshot-test every `Problem` and finding text in both languages (`insta`), so that wording and plural errors (T-20) show up in review.
- Add a lint test that fails when a German text says `1` followed by a plural noun.

**7. End-to-end scripts in the user's real environment.**
- Run once per release on Windows with German Excel: export a sheet as "CSV (Trennzeichen-getrennt)" and as "CSV UTF-8", run the folder workflow, open the output in Excel again.
- This is where BOM, CR LF, `sep=` and number formats meet; most of the findings above sit on that boundary.

**8. Exploratory charters for each phase.**
- Besides the scripted Xvfb check of each phase, spend 30 minutes per phase on a charter such as "break the reading page with real exports" or "make the review and apply disagree", run on public data rather than the project's own generated files.
- The project's own generator produced none of the high-severity findings above.
