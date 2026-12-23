# splitter: design

This document is the design of the MVP. It started as the specification for the first implementation
and is kept up to date: decisions taken during implementation are recorded in section 14.

## 1. The product in one paragraph

Analysts regularly receive CSV files from data providers in which one column crams several pieces of information into free text. A typical example is a product name like `Intel Core i7-12700K, 12C/20T, 3,60GHz, boxed`.

The tool works like this:

1. It analyses the whole column and finds recurring structure.
2. It proposes new columns one at a time (e.g. "a number followed by GHz").
3. The user accepts each proposal (and names the new column) or declines it.
4. Accepted proposals are saved as a **recipe**: a human-readable TOML file that can be re-applied headless to next month's delivery.

The original column is always kept. Any text that no accepted rule covers goes into a **residual** column, which shows how complete the split is. The tool is domain-agnostic: it has no built-in knowledge about IT products or any other domain.

**Users:** technical analysts, mostly not programmers. Power users may write regexes.

**Data:** typically 1k–100k rows. Content is often German: decimal comma, `;` as delimiter, and Windows-1252 files are common. The locale must be configurable.

## 2. Scope

### In the MVP

- **Commands:** `init` (project folder), `inspect`, `review` (interactive, in the terminal), `apply` (headless), `test` (evaluation against a gold file)
- **Proposal kinds:** value, flag and category
- **Decisions:**
  - accept (with a column name, optionally with an edited regex)
  - ignore (mark as noise)
  - hard decline
  - soft decline
  - skip
  - manual rule
  - undo
  - name the residual (use it as a field of its own, see 5)
- **Rule features:** an optional exclusion pattern (`unless`) on every step; vocabulary lists (`values`) for category steps
- **Files:** recipe TOML, decision log JSONL, apply report JSON
- **Normalization:** a minimal chain of `trim`, `lowercase`, `uppercase`, `replace`, `regex_replace` and `map` (lookup table)

### Out of scope: design so these can be added later, but do not build them

- ML ranking and LLM proposals
- Git integration and sync
- a data versioning store
- manual cell overrides
- dummy-variable expansion and count columns
- more normalization ops (fuzzy matching, unit conversion) and a normalization UI
- a shared team library
- quarantine output and SQL export
- UI translations
- multiple source columns per recipe

## 3. Tech stack

- Rust (latest stable, edition 2024), as a Cargo workspace. License: MIT.
- **Crates:**
  - `csv`, `encoding_rs`
  - `regex` (≥ 1.10, for the half word boundaries `\b{start-half}` / `\b{end-half}`)
  - `serde`, `toml`, `serde_json`
  - `clap` (derive)
  - `console` (plus `dialoguer` if useful) for the terminal UI
  - `sha2`; `uuid` or `rand` for IDs; `jiff` or `time` for timestamps
  - `thiserror` in core, `anyhow` in the CLI
  - `assert_cmd` and `tempfile` for tests
- **Do not use polars or arrow.** Rows are processed as strings; `apply` writes the output row by row from the decoded file held in memory (section 14, Performance).
- **Do not use `fancy-regex`** or any other backtracking engine. User regexes must stay linear-time.
- **Distribution goal:** one self-contained binary per platform (Linux, Windows), with no runtime dependencies.

## 4. Architecture

```
crates/
  splitter-core/      library: no terminal/UI code, no printing
    io/          CSV dialect + encoding detection, column loading, sampling, input hashing
    reading      how a file is read: ReadingSettings, header row, delimiter (see 20)
    tokenize/    tokenizer, shapes, unit-suffix learning
    propose/     Proposer trait + proposers, Ranker trait + heuristic ranker, pattern evaluation
    recipe/      data model, TOML (de)serialization, validation, format versioning + migration hook
    apply/       apply engine, residual, report
    normalize/   normalization ops
    session/     ReviewSession: the state machine that every UI talks to
    log/         decision log (DecisionSink trait + JSONL writer)
    eval/        evaluation against a gold file
    project/     project discovery + config
    profile/     column profile for the column check: shapes, parts, amounts, characters, … (see 18)
    suggestion   rule catalogue over a profile, prepared steps for the review (see 18)
  splitter-cli/       binary `splitter`: clap commands, terminal review loop, formatting
  splitter-gui/       binary `splitter-gui`: egui review screen (added after the MVP, see 14)
```

Rules:

- Core returns typed results, and the CLI formats them. Put all user-facing CLI strings in one module, to make translation possible later.
- A future `splitter-gui` (egui) must be buildable on `ReviewSession` without changing core.
- **Determinism:**
  - Same input + same recipe + same engine version ⇒ byte-identical output.
  - Same input + same config ⇒ identical proposals in identical order.
  - To get there, use ordered collections or explicit sorting with tie-breakers. Never iterate a `HashMap` to produce output. For IDs derived from content, use sha256, never `DefaultHasher`.

## 5. Core concepts

### One rule representation (the central simplification)

Every accepted proposal becomes a **regex over the original cell** (or over one extracted column).

- Extraction reads the original text, or the value as written in the column of another `extract_value` step that the step names as its `source` (section 23). Rules may overlap.
- Proposers only *generate* regexes, and `apply` only *executes* them.
- As a result, `apply` stays simple, power users can read and edit every rule, and future ML or LLM proposers only have to output regexes.

Generated patterns are case-insensitive and delimited with half word boundaries, so that tokens starting or ending with a non-word character (`15,6"`) still work: `(?i)\b{start-half}(…)\b{end-half}`.

### Step types

A TOML tagged enum with a `type` field:

- **`extract_value`**: the output is capture group `group` of the chosen match, passed through the step's normalization chain and range check; `missing_value` (default empty) if there is no match. When a cell has several matches, `on_multiple` decides:
  - `"none"` (**default**): the cell gets `missing_value` and the row is counted as *ambiguous*. The tool never guesses silently.
  - `"first"`, `"last"`, or `"join"` (separator `join_with`, default `"|"`): explicit opt-in.
- **`extract_flag`**: the output is `true_value` or `false_value` (default `"1"` / `"0"`), depending on whether the pattern matches. Note that `false_value` means "not mentioned", not "no"; set `false_value = ""` when "not mentioned" should be unknown rather than 0 (see "Missing, absent and ambiguous values").
- **`ignore`**: produces no output column, but its matches count as covered. This removes noise, such as words that appear in every row, from the residual.

### Normalization ops

A chain of ops on an `extract_value` step, applied in order to the extracted value (TOML tagged enum, `op` field). Section 20 plans the same ops as preparation rules that change cells before splitting:

- `trim`, `lowercase`, `uppercase`
- `replace` (`from`, `to`): plain text
- `regex_replace` (`pattern`, `with`): `$1`-style group references allowed
- `map`: lookup table from variant to canonical value, for synonyms such as `Win11 Pro` → `Windows 11 Pro`.
  - The table is inline (`table = { "from" = "to", … }`) or in a two-column CSV file (`file`, path relative to the project root, header `from;to`). Exactly one of the two.
  - `case_insensitive` (default `true`): compare after case-folding and trimming.
  - `default`: what happens to values not in the table: `"keep"` (default, value unchanged), `"empty"`, or `"error"` (counted as a warning in the report and in `--strict` mode).
  - Map files are part of the recipe's inputs: their sha256 goes into the apply report.

### Exclusion pattern (`unless`)

Rust's `regex` crate has no lookbehind or lookahead, so a rule like "Kühler, but not in *ohne Kühler*" can't be written as one pattern. Every step therefore accepts an optional `unless` regex:

- A match of `pattern` is discarded if its span (group 0) overlaps any match of `unless` in the same cell.
- Example: flag `Kühler` with `unless = 'ohne\s+Kühler'` gives 0 for `boxed, ohne Kühler` and 1 for `boxed, mit Kühler`.
- Spans matched only by `unless` are not covered; they stay in the residual unless another step covers them.
- Statistics, previews and `apply` all respect `unless`.

### Vocabulary lists (`values`)

Category proposals become `extract_value` steps; there is no separate step type for them. Instead of a hand-written alternation, such a step stores its vocabulary as a list:

- A step has **either** `pattern` **or** `values`, never both (validation error otherwise).
- `values` is compiled internally to `(?i)\b{start-half}(…|…)\b{end-half}`: entries escaped, deduplicated case-insensitively, longest first.
- The output is the list entry in its canonical spelling as written in `values`, not the spelling in the cell (`intel` in the cell gives `Intel`).
- The list is the authoring format: it keeps large vocabularies readable in the recipe and is the hook for fuzzy matching later.
- In review, the user can remove entries from a proposed vocabulary before accepting (power users edit the list in the TOML).

### Missing, absent and ambiguous values

Input is incomplete in arbitrary combinations: any field can be missing from any row. The design handles this because each rule finds its field by content (shape, unit, context word, vocabulary), never by position, and rules are independent of each other. The following rules keep it that way and make the gaps visible:

- **No position-based rules from the proposal engine.** Proposers must never generate rules that depend on token order or field count (e.g. "the first `#GB` is RAM"); they break as soon as an earlier field is missing. Document in the README that hand-written rules should avoid this too.
- **Three states, kept apart:**

  | State | Example | Output |
  |---|---|---|
  | present | `16GB RAM` | the value |
  | explicitly absent | `ohne SSD`, `ohne Betriebssystem` | a real value such as `none`, captured by its own rule or an alternative in the pattern plus `map` |
  | not mentioned | nothing in the text | `missing_value` (default empty = unknown) |

  Explicit absence is captured with ordinary means: an alternative in the value pattern mapped to `none` (see the `Betriebssystem` example), or an `unless` on the positive rule. Document this as a pattern in the README.
- **`missing_value`** per step (default `""`): what a cell gets when nothing (valid) matched, e.g. `"NA"`.
- **`range`** per value step, optional: `range = { min = 2, max = 256 }`, checked after normalization.
  - The value must parse as a number; if it doesn't, the row is counted as *out of range*. `decimal_mark = "comma"` or `"point"` in the range says how the values write numbers (`range = { min = 2, max = 16, decimal_mark = "comma" }` reads `1.299,00` as 1299); a range without it reads a comma as the decimal mark only when there is no point.
  - Values outside the range become `missing_value` and are counted as *out of range*. This is the plausibility check that separates e.g. RAM from storage when both use `GB` without a context word.
  - With `on_multiple = "none"`, out-of-range matches are discarded *before* deciding whether a cell is ambiguous: `16GB, 512GB` with a RAM rule `range = { min = 2, max = 256 }` yields `16`, not "ambiguous".
- **Field status per row and step**, computed by `apply`, the session preview and `test`:
  - `matched`
  - `not_mentioned`: no match, and nothing suspicious in the residual
  - `ambiguous`: several different valid values with `on_multiple = "none"`; the same value found twice (`16GB / 16GB`) is one value
  - `out_of_range`
  - `unrecognized?`: no match, but the residual contains a token with one of the generic shapes the step matched when it was created (stored in `stats.shapes`, at most 5). This separates "the field really is missing" from "a rule is missing" (`16 GB DDR5`, `16G`). Steps without stored shapes (manual rules) never report it.

### Residual

For each row:

1. Remove from the original text every span matched (whole match, group 0, after `unless` filtering) by any step of the recipe that reads it.
2. Collapse each remaining run that consists only of separators and whitespace into a single space, then trim.

An empty residual means the row is fully explained.

### The residual as a field

For open-vocabulary fields whose boundaries depend on meaning rather than shape (e.g. model names like `ThinkPad X1 Carbon Gen 11`), the strategy is subtraction: extract everything else, and what remains is the field. The residual column's name is configurable (`[output] residual_column`), so naming it `Modell` is all it takes.

The review supports this with a hint. When the residual looks like a single field, it offers to name it. Heuristic (v1, tune on real data):

- ≥ 70 % of sampled rows have a non-empty residual,
- in ≥ 80 % of those, the residual is one contiguous span of the original text (no gap between leftover pieces other than covered spans at the edges),
- and the residual values are mostly distinct (distinct ratio ≥ 0.3).

Where the data has clear delimiters, a manual "between two anchors" regex (e.g. after the brand, up to the first comma) is the alternative; document it in the README as a pattern.

### Output

- All input columns, unchanged (the original is always kept).
- One column per output-producing step, in recipe order.
- The residual column.

Placement is `after_source` (default: the new columns come directly after the source column) or `end`. The output keeps the input's delimiter and is written as UTF-8; `--bom` adds a byte-order mark so Excel opens it correctly.

## 6. Proposal engine (v1 heuristic, expected to be tuned on real data)

The pipeline is: sample → tokenize → candidates (from the proposers) → evaluate by executing each regex on the sample → filter and deduplicate → rank.

1. **Sample:** up to `sample_size` (default 20 000) non-empty cells, spaced evenly across the file. Sampling must be deterministic.

2. **Tokenize.** Separators are configurable; the defaults are whitespace and `,` `;` `|` `/` `(` `)` `[` `]`.
   - A `,` or `.` between two digits belongs to the number (`3,6`, `1.000`).
   - `-` and `"` are not separators (`i7-12700K`, `USB-C`, `15,6"`).
   - **Unit learning:** an alphabetic token of at most 5 characters is a *unit suffix* if it directly follows a pure number token in ≥ 80 % of its occurrences, and does so at least `min_support` times. A number, the whitespace after it and a unit suffix are merged into one token (`3,6 GHz`). Learned units belong to the session; they are not stored in the recipe, because the regexes are self-contained.
   - Every token carries byte spans into the original cell.

3. **Shapes.**
   - A number (`\d+(?:[.,]\d+)?`) becomes `#`.
   - A letter run becomes `a`, unless it is an *anchor*: a case-folded letter run occurring in at least `min_support` rows (default: max(20 rows, 1 % of the sample)). Anchors stay literal.
   - Whitespace between a number and a unit is dropped from the shape; the regex uses `\s?` there.
   - Other characters stay literal.

   Compute shapes at two levels: *generic* (every letter run becomes `a`) and *anchored* (anchors stay literal).

4. **Proposers.** They implement:

   ```rust
   trait Proposer {
       fn name(&self) -> &str;
       fn propose(&self, ctx: &ProposalContext) -> Vec<Candidate>;
   }
   ```

   - **`shape`** produces kind **value**: one candidate per shape (at both levels) whose tokens have more than one distinct value.
     - If the shape is `#` followed by a literal unit, capture only the number; the unit is shown in the proposal's description.
     - If uniqueness (see step 5) is below 0.8, also generate context-refined candidates: the shape followed or preceded by a frequent anchor token. For example, `#GB` followed by `SSD` gives `(\d+)\s?GB\s+SSD`. Capture only the shape part.
   - **`literal`** produces kind **flag**: one candidate per constant token (one distinct case-folded value) whose coverage lies between `flag_min` (2 %) and `flag_max` (98 %).
   - **`category`** produces kind **category**:
     1. Take constant tokens that are mutually exclusive (they appear together in < 1 % of the rows that contain either) and sit at similar relative positions in the cell (|Δ mean relative position| < 0.1).
     2. Group them into connected components.
     3. A group with at least 2 members and a combined coverage of at least 20 % becomes a candidate. It carries its members as a `values` list (canonical spelling = the most frequent spelling in the sample), compiled to a regex as described in 5.

5. **Evaluate.** Execute every candidate's regex on the sample. All numbers shown to the user come from this execution, never from the tokenizer's counts, so the preview shows exactly what `apply` will do. The statistics are:
   - coverage (rows with at least one match)
   - uniqueness (the share of covered rows with exactly one match)
   - number of rows with several matches
   - number of distinct values and the top 10 values
   - 8 examples, chosen to show diverse values
   - up to 5 non-matching examples

6. **Filter and deduplicate.** Drop a candidate when:
   - its coverage is below `min_coverage` (default 2 %);
   - it is hard-declined in the recipe (compared by `kind` + `pattern`);
   - it was soft-declined in this session;
   - all its matches lie inside spans already covered by accepted or ignore steps.

   Proposals are therefore always computed on the residual, and the queue is recomputed after every accept and every ignore.

   When candidates' matched spans overlap by at least 90 %, keep the one with the higher score. Keep up to 3 of the others as `alternatives`.

7. **Rank.** Rankers implement a `Ranker` trait; the MVP has a `HeuristicRanker`:
   - `score = coverage × uniqueness`
   - Ties are broken by kind (value, then category, then flag), then by pattern string.
   - Weights and thresholds live in `project.toml` under `[proposals]`.

**Proposal IDs** are derived from content: `prp_` + the first 12 hex characters of sha256(kind + pattern).

Every proposal also has a human-readable `display` (the token view), e.g. `[number] GHz`, `[letters][number]-[number][letters]` or `Intel | AMD`.

## 7. ReviewSession API (core)

A sketch; refine the types as needed:

```rust
impl ReviewSession {
    pub fn start(sample: ColumnSample, recipe: Recipe, cfg: &ProjectConfig,
                 log: Box<dyn DecisionSink>) -> Result<Self>;
    pub fn current(&self) -> Option<&Proposal>;
    pub fn alternatives(&self) -> &[Proposal];
    pub fn queue_len(&self) -> usize;
    pub fn open_proposals(&self) -> impl Iterator<Item = &Proposal>;
    /// Brings any open proposal to the front; not a decision.
    pub fn focus(&mut self, id: &ProposalId) -> Result<()>;
    /// Rows with the original, the accepted columns, the current proposal (shown dimmed) and the residual,
    /// spread over the sample or limited to rows without a match or needing attention.
    pub fn preview(&self, rows: usize, selection: PreviewRows) -> Preview;
    /// Share of letters and digits in columns, now and if the current proposal is accepted.
    pub fn split_progress(&self) -> SplitProgress;
    pub fn remove_step(&mut self, id: &StepId) -> Result<()>;
    /// Live check of an edited or manual regex before confirming it.
    pub fn evaluate_pattern(&self, kind: Kind, pattern: &str, group: usize) -> Result<PatternStats>;
    pub fn accept(&mut self, name: &str, edited: Option<PatternEdit>) -> Result<StepId>;
    pub fn ignore(&mut self) -> Result<StepId>;
    pub fn hard_decline(&mut self) -> Result<()>;
    pub fn soft_decline(&mut self) -> Result<()>;
    /// No decision; the proposal moves to the end of the queue.
    pub fn skip(&mut self) -> Result<()>;
    pub fn add_manual(&mut self, kind: Kind, name: &str, pattern: &str, group: usize) -> Result<StepId>;
    /// Set or change the `unless` pattern of the current proposal (before accepting) or of an accepted step.
    pub fn set_unless(&mut self, target: Target, unless: Option<&str>) -> Result<()>;
    /// Set range, on_multiple or missing_value on the current proposal (before accepting) or an accepted step.
    pub fn set_range(&mut self, target: Target, range: Option<Range>) -> Result<()>;
    pub fn set_on_multiple(&mut self, target: Target, mode: OnMultiple) -> Result<()>;
    pub fn set_missing_value(&mut self, target: Target, value: &str) -> Result<()>;
    /// Remove entries from the current proposal's vocabulary before accepting.
    pub fn edit_values(&mut self, keep: &[String]) -> Result<()>;
    /// Some(stats) when the residual looks like a single field (heuristic in 5).
    pub fn residual_hint(&self) -> Option<ResidualHint>;
    pub fn name_residual(&mut self, name: &str) -> Result<()>;
    /// Reverts the last decision, of any type.
    pub fn undo(&mut self) -> Result<()>;
    /// Share of rows with a non-empty residual, and the most frequent leftover tokens.
    pub fn residual_summary(&self) -> ResidualSummary;
    pub fn recipe(&self) -> &Recipe;
}
```

Semantics:

- **Hard decline:** stored in the recipe under `[declined]` and never proposed again for this recipe.
- **Soft decline:** hidden for the rest of the session only, and logged as a weaker negative signal.
- **Skip:** no decision; the proposal moves to the end of the queue.
- **Ignore:** becomes an `ignore` step.
- **Column names** must be non-empty and unique among both the input headers and the output columns.
- **Re-opening a recipe resumes the review:** accepted steps define the covered spans, and declined patterns stay excluded.
- The session does no I/O of its own, except through the injected `DecisionSink`.

## 8. Files and formats

### Project folder (created by `splitter init`)

```
<project>/
  project.toml
  checks.toml     which columns of which files are kept or split (written by the GUI)
  recipes/        *.toml
  tests/          gold files (*.csv)
  log/            decision logs (*.jsonl)
  out/            outputs + reports (gitignored)
  .gitignore      out/, examples/private/
```

Commands find the project by walking up from the current directory until they find a `project.toml`, the way git finds a repository. `apply` also works outside a project if `--recipe` is given explicitly.

### project.toml

```toml
format_version = 1
name = "Lieferant X"
locale = "de-DE"

[log]
enabled = true
values = "full"      # full | hashed | none: how much cell content goes into the logs
user = ""            # empty = OS user name

[proposals]
sample_size = 20000
min_coverage = 0.02
flag_min = 0.02
flag_max = 0.98
missing_value = ""         # default for new steps; "" = unknown
ask_missing_value = false  # true: the review asks for missing_value on every accept

[apply]
drift_tolerance = 0.05
```

### Recipe

Keep the layout merge-friendly, so that recipes can be versioned in git by several people:

- stable IDs
- steps stored as tables keyed by their ID
- the step order kept as a separate list
- deterministic serialization

`stats` holds the coverage on the sample at the time the step was created; it is the baseline for drift warnings. When loading, a recipe with a newer `format_version` is a clear error. Older versions go through a migration hook, which has no migrations yet.

```toml
format_version = 1
engine_version = "0.1.0"
id = "rcp_3f9a1c2e7b10"
name = "prozessoren"
created = "2026-12-11T10:15:00Z"
order = ["stp_a1b2c3d4e5f6", "stp_3c4d5e6f7a8b", "stp_4d5e6f708192", "stp_0b1c2d3e4f50", "stp_6a7b8c9d0e1f", "stp_7f8e9d0c1b2a", "stp_9e8d7c6b5a40"]

[input]
column = "Bezeichnung"
key_column = "Artikelnummer"   # optional; must exist, warn if not unique; used in reports
delimiter = ";"
encoding = "windows-1252"
has_header = true
clean_spaces = true             # optional; runs of spaces become one, cells trimmed (written only when true)

[output]
placement = "after_source"
residual_column = "Modell"       # default "<source>_Rest"; here named because the residual is the model name

[steps.stp_a1b2c3d4e5f6]
type = "extract_value"
name = "Takt_GHz"
source = "Bezeichnung"
pattern = '(?i)\b{start-half}(\d+(?:[.,]\d+)?)\s?GHz\b{end-half}'
group = 1
on_multiple = "first"                     # explicit opt-in: base clock comes before boost clock in this data
normalize = [{ op = "replace", from = ",", to = "." }]
range = { min = 0.5, max = 7 }
origin = { proposer = "shape", proposal = "prp_5d41402abc4b", by = "analyst1", at = "2026-12-11T10:16:02Z" }
stats = { coverage = 0.962, uniqueness = 0.991, shapes = ["#GHz"] }

[steps.stp_3c4d5e6f7a8b]
type = "extract_value"
name = "RAM_GB"
source = "Bezeichnung"
pattern = '(?i)\b{start-half}(\d+)\s?GB\b{end-half}'
# on_multiple defaults to "none"; the range rules out storage sizes, so "16GB, 512GB" gives 16
range = { min = 2, max = 256 }
missing_value = "NA"
stats = { coverage = 0.71, uniqueness = 0.64, shapes = ["#GB"] }

[steps.stp_4d5e6f708192]
type = "extract_value"
name = "Hersteller"
source = "Bezeichnung"
values = ["Intel", "AMD"]                # category: vocabulary list instead of a pattern
typos = "auto"                           # also take misspellings of the values (default "off")
aliases = { Intle = "Intel" }            # other spellings a person confirmed: exact, never "corrected"
not_typo = ["Intern"]                    # words a person declared to be no misspelling
origin = { proposer = "category", proposal = "prp_c4ca4238a0b9", by = "analyst1", at = "2026-12-11T10:16:40Z" }
stats = { coverage = 0.998, uniqueness = 1.0 }

[steps.stp_0b1c2d3e4f50]
type = "extract_flag"
name = "boxed"
source = "Bezeichnung"
pattern = '(?i)\b{start-half}boxed\b{end-half}'

[steps.stp_6a7b8c9d0e1f]
type = "extract_flag"
name = "mit_Kuehler"
source = "Bezeichnung"
pattern = '(?i)\b{start-half}Kühler\b{end-half}'
unless = '(?i)\bohne\s+Kühler'           # negation: "ohne Kühler" gives 0
false_value = ""                         # not mentioned = unknown, not "no cooler"

[steps.stp_7f8e9d0c1b2a]
type = "extract_value"
name = "Betriebssystem"
source = "Bezeichnung"
pattern = '(?i)\b{start-half}(Win(?:dows)?\s?1[01](?:\s?(?:Pro|Home))?|ohne\s+Betriebssystem)\b{end-half}'
normalize = [
  { op = "map", case_insensitive = true, default = "keep", table = { "Win11 Pro" = "Windows 11 Pro", "Win 11 Pro" = "Windows 11 Pro", "Win10 Home" = "Windows 10 Home", "ohne Betriebssystem" = "none" } },
]
# "ohne Betriebssystem" (explicitly absent) gives "none"; no OS mentioned gives "" (unknown)
# a large table can live in a file instead: { op = "map", file = "maps/os.csv" }  (two columns: from;to)

[steps.stp_9e8d7c6b5a40]
type = "ignore"
source = "Bezeichnung"
pattern = '(?i)\b{start-half}Prozessor\b{end-half}'

[declined.prp_7c6a180b3687]
kind = "value"
pattern = '(?i)\b{start-half}(\d+)\b{end-half}'
by = "analyst1"
at = "2026-12-11T10:17:40Z"
```

### Decision log

- One file per session, `log/<UTC timestamp>_<user>_<session id>.jsonl`, written append-only. Separate files avoid merge conflicts when the project is synced with git.
- Every line has the fields `schema` (currently 6), `ts`, `session`, `user`, `recipe_id` and `event`; `recipe_id` is left out on `column_checked`, `file_accepted`, `suggestion_answered` and `reading_confirmed`, which belong to no recipe.
- **Events:**
  - `session_start`: input file name, sha256, row count, column, engine version
  - `proposal_shown`
  - `decision`: one of `accept`, `ignore`, `hard_decline`, `soft_decline`, `skip`, `manual`, `edit_step`, `name_residual`, `remove_step` or `undo`. It includes the proposal (kind, proposer, pattern, display, stats, rank, score), and the edited pattern and column name if there are any.
  - `session_end`
  - `column_checked`: input file name, sha256, column and `outcome`, the verdict (`{"verdict":"keep"}` or `{"verdict":"split","recipe":"recipes/x.toml","done":true}`), or `null` when a verdict is taken back. Written by the GUI's column checklist into a log of its own per file visit.
  - `file_accepted`: input file name, sha256, row count and the output written (`null` when every column is kept).
  - `suggestion_answered`: input file name, sha256, column, `rule` (its stable name), `answer` (`leave` or `change`), `rows` it is about and `examples`, which follow the privacy setting (hashed, or left out with `"none"`). Written by the GUI with `change` when a suggestion is added, and with `leave` for each one still shown when the column is kept or opened for splitting.
- Schema 2 added `column_checked` and the optional `recipe_id`, schema 3 `file_accepted`, schema 4 `suggestion_answered`, schema 5 `reading_confirmed` (the file and how it is read, only what differs from the default reading, the cells each preparation rule changed per column, and the columns to check again), and schema 6 dropped `pre_set` from `suggestion_answered`; older lines stay valid.
- **Privacy:** with `values = "hashed"`, example values and top values are replaced by sha256 hashes; with `"none"` they are left out.
- **Purpose:** training data for a later ranking model. Record features, not just outcomes.

```json
{"schema":2,"ts":"2026-12-11T10:16:02Z","session":"ses_…","user":"analyst1","recipe_id":"rcp_…","event":"decision","decision":"accept","proposal":{"id":"prp_…","kind":"value","proposer":"shape","pattern":"…","display":"[number] GHz","rank":1,"score":0.953,"stats":{"coverage":0.962,"uniqueness":0.991,"distinct":41}},"edited_pattern":null,"step_id":"stp_…","column_name":"Takt_GHz"}
```

### Checklist (`checks.toml`)

Kept in the project root, one table per file (path relative to the project, forward slashes), one entry per decided column:

```toml
format_version = 1

[files."exports/januar.csv".columns.Artikelnummer]
verdict = "keep"

[files."exports/januar.csv".columns.Bezeichnung]
verdict = "split"
recipe = "recipes/januar.toml"
done = true

[files."exports/januar.csv".accepted]
sha256 = "686ad8abc866b45a35d1f1fcff8470c75f34a193012fce515253c05eadca7df5"
rows = 80
output = "out/januar_split_686ad8ab.csv"
```

- `accepted` is written when the file is accepted: its fingerprint, its rows and the output (left out when every column is kept). Changing a verdict removes it again; a file whose content no longer matches the fingerprint is listed as changed.
- Without a project nothing is written; the GUI says so and keeps the verdicts for the visit only.

### Apply output and report

- `out/<recipe>_<first 8 chars of input sha256>.csv`, or `out/<file>_split_<…>.csv` when several recipes split the file or a file is accepted in the GUI, plus a `.report.json` next to it. With one recipe the report contains the following; with several it holds the input file, its sha256, the row count and the duration once, and this report per recipe under `recipes`:
  - the input file name, its sha256 and the row count
  - the duration
  - per step: coverage, drift (current coverage − coverage at creation), and the count of each field status (`matched`, `not_mentioned`, `ambiguous`, `out_of_range`, `unrecognized?`, `unmapped`, `corrected`) with up to 5 example rows each for the statuses worth a look (all but `matched` and `not_mentioned`) (identified by key column if set, else row number)
  - the number of rows with a non-empty residual, and the top residual tokens
  - `ragged_rows`: the rows with more fields than the header (`extra_fields`) and with fewer (`missing_fields`), each with up to 5 examples (key column, else `line <n>` of the file)
  - `warnings`: objects with a stable `kind` (`drift`, `status_needs_attention`, `duplicate_keys`, `dialect_mismatch`, `extra_fields`, `overlapping_claims`), its figures and the English `message`. `unexpected_shapes` is the same kind of warning, given when a folder's next file takes over the checks (see section 18), not in an apply report
  - `reading`: encoding, delimiter, quotes, header row, the rows and columns left out, and each preparation rule with the cells it changed per column (`cells_changed`)
  - `report_version` (2 since warnings became objects, 3 since `reading`; reports without it list warnings as plain strings)
- The console prints a compact summary, including the status counts per column.
- A drift warning is raised when a step's coverage drops by more than `drift_tolerance`.
- `--status-column` adds one column (`<source>_Status`, placed after the residual) listing the problems per row, e.g. `RAM_GB:ambiguous; SSD_GB:unrecognized?`; empty when every field is `matched` or `not_mentioned`. This lets analysts filter exactly the rows that need attention in a spreadsheet.

### Gold file (`tests/<name>.csv`)

- Columns: the source column with the original text, plus one column per output column name holding the expected values. Flags are written as 1/0, and an empty cell means no value is expected.
- `splitter test` reports accuracy per column and row accuracy (all columns exactly right), and lists the mismatches.
- It exits with code 1 if row accuracy is below `--min-row-accuracy`.

## 9. CLI

```
splitter init [DIR]
splitter inspect <CSV> [--column NAME]
splitter profile <CSV> --column NAME
splitter review <CSV> --column NAME [--recipe PATH | --name NAME]
splitter apply  <CSV> --recipe PATH [--recipe PATH ...] [--out PATH] [--strict] [--bom] [--status-column]
splitter apply  <FOLDER> [--strict] [--bom] [--status-column]
splitter test   --recipe PATH --gold PATH [--min-row-accuracy 0.9]
splitter check  <FOLDER>
```

- `check` and `apply <FOLDER>` need the folder inside a project. `check` exits with 1 while any file is not accepted; `apply <FOLDER>` rewrites the outputs of accepted, unchanged files (to the path recorded in `checks.toml`) and lists the others as skipped.

- `inspect` shows the detected dialect and encoding, and the headers with their fill rates. With `--column`, it also shows sample values and token statistics for that column.
- `profile` reads every row of one column and prints the column check's views as text, findings marked with `!`, then the suggestions with their rule names, examples and proposed answers (section 18), so a profile can be checked without the GUI.
- Global options `--delimiter` and `--encoding` override detection.
- **Exit codes:** 0 = OK; 1 = error (bad recipe, missing column, I/O or parse error); 2 = finished, but with warnings: drift, residual, `ambiguous`, `out_of_range` or `unrecognized?` rows, or `map` errors (only when `--strict` is given).

**Detection:**

- **Encoding:** strip a UTF-8 BOM; a UTF-16 byte order mark means UTF-16 (see 14). Valid UTF-8 is read as UTF-8; anything else as Windows-1252.
- **Delimiter:** try `;`, `,`, `\t` and `|` with a real CSV parser on the first 100 records, and choose the one that gives a consistent field count greater than 1. On a tie, choose `;` for `de-*` locales and `,` otherwise.
- A header row is assumed. Duplicate header names are an error. A column without a name that is empty in every row is left out (spreadsheets save such columns when cells beyond the data were once touched; `inspect` and the GUI's file header say how many); one column without a name that holds values is read (e.g. the index column pandas writes), several are an error (`unnamed_columns`) that names their positions. When the first row cannot be the header (empty, or several columns with values but without a name, as with a title such as "Artikelexport Dezember;;;;" above the table), reading stops with `title_above_header`, which proposes the first of the first 20 rows that can be the header and holds more than twice as many values as every row above it (`Fix::ReadFromHeaderRow`); the condition keeps a header with gaps (`a;;;b`) from losing to a fuller data row. Read with that header row (section 20), the rows above are left out and counted (`rows_above_header`).

### Review screen (terminal)

A single-key loop with colours, via `console` (which also works on Windows):

```
Proposal 3/17 · VALUE · shape          coverage 96.2 % · unique 99.1 % · 41 distinct
Pattern  [number] GHz
Regex    (?i)\b{start-half}(\d+(?:[.,]\d+)?)\s?GHz\b{end-half}
Top      3,60 (2 104) · 4,20 (1 877) · 2,10 (1 402) · …
Examples
  Intel Core i7-12700K, 12C/20T, ⟦3,60GHz⟧, boxed     →  3,60
  AMD Ryzen 9 7950X, 16C/32T, ⟦4,50GHz⟧, tray          →  4,50
No match
  Intel Xeon Silver 4410Y, 12C/24T, tray
Residual: 71 % of rows non-empty → 68 % if accepted
[a]ccept [i]gnore [x] hard decline [d] soft decline [s]kip [e]dit regex [m]anual
[n]ext alternative [w] unless-pattern [v]ocabulary [g] range [o]n-multiple
[p]review table [u]ndo [q]uit+save
```

When `residual_hint()` fires, show a banner above the proposal:

```
Residual looks like one field (82 % of rows, e.g. "ThinkPad X1 Carbon Gen 11", "ProBook 450 G10")
[r] name the residual as a column
```

- The matched span is highlighted in colour; the `⟦⟧` brackets exist only in this sketch.
- `[p]` shows a table with the original, the accepted columns, the proposed column (dimmed) and the residual.
- Accepting asks for the column name.
- Edit and manual show live statistics via `evaluate_pattern` before the user confirms. An invalid regex shows the error and lets the user retry.
- Proposal statistics show how many sample rows would be `ambiguous` under the default `on_multiple = "none"`. `[g]` sets a `range` (prefilled with the 1st–99th percentile of the numeric values, for the user to adjust) and `[o]` changes `on_multiple`; both show updated statistics before confirming. Accepting also asks for `missing_value` only if the project sets `ask_missing_value = true`; otherwise the project default (`[proposals] missing_value`, default `""`) is used.
- `[w]` sets an `unless` pattern on the current proposal and shows the updated statistics (how many matches it removes) before confirming.
- `[v]` (category proposals only) lists the vocabulary with per-entry counts and lets the user deselect entries.
- The recipe is saved after every decision (so nothing is lost if the program crashes) and on quit.

## 10. Quality requirements

**Performance** (release build, 100k rows):

- first proposal in < 3 s
- recomputation after a decision in < 0.5 s
- `apply` with 10 steps in < 3 s

Check this with an `#[ignore]` test or a small benchmark on a generated file.

**Unit and core tests:**

- **Tokenizer and shapes:** decimal comma, units, separators, spans.
- **Regex generation:** every generated regex matches every token of its group.
- **Detection:** a Windows-1252 fixture with `;` as delimiter.
- **Apply:** residual, `on_multiple` (including the `"none"` default), flags, ignore, placement.
- **Incomplete input:** a fixture where RAM, storage and CPU are each missing in every combination (all 8). Every present field is extracted, every missing one gets `missing_value`, no value lands in the wrong column; `range` resolves `16GB, 512GB`; each field status (`matched`, `not_mentioned`, `ambiguous`, `out_of_range`, `unrecognized?`) is produced at least once; `false_value = ""`; explicit absence (`ohne Betriebssystem` → `none`) vs. not mentioned (empty); `--status-column` output.
- **`unless`:** `ohne Kühler` vs. `mit Kühler`; an overlapping exclusion removes the match, a non-overlapping one doesn't; excluded spans stay in the residual.
- **Vocabulary lists:** compilation (escaping, longest first, case-insensitive dedupe), canonical-spelling output, `pattern` + `values` together is a validation error.
- **Normalization:** all ops, including `map` with inline table and file, `case_insensitive`, and each `default` mode.
- **Residual hint:** fires on a fixture where the model name is the only leftover, and does not fire on a fixture with scattered leftovers.
- **Recipe round-trip:** serialize → parse gives an equal recipe, and serialization is byte-stable.
- **Session flows:** accept, decline, skip, undo; a hard-declined proposal never reappears; resuming from a saved recipe.
- **Determinism:** two runs give identical proposals and byte-identical output.
- **Gold evaluation.**

**CLI integration tests** (the built binary run with `std::process::Command`) cover `init`, `inspect`, `apply` and `test`. The interactive loop stays thin: its logic lives in the session and is tested there.

**Fixtures:** generate a **synthetic** CSV of German product names, around 300 processor and notebook names, `;`-delimited, with one copy in UTF-8 and one in Windows-1252, plus a matching gold file. The user's real example data goes into `examples/private/`, which is gitignored. Never commit real data unless the user explicitly says to.

**CI** (GitHub Actions): fmt, clippy with `-D warnings`, and the tests, on ubuntu and windows; the minimum Rust versions; the dependencies' licences.

## 11. Milestones

| Milestone | Content |
|---|---|
| **M0 Skeleton** | Workspace and crates, LICENSE (MIT), README (purpose and a quickstart stub), CI, `docs/DESIGN.md` (kept up to date with decisions) |
| **M1 Input** | Dialect and encoding detection, column loading, sampling, input hash; the `inspect` command |
| **M2 Recipe + apply** | Data model, TOML I/O, validation, normalization, apply, residual, report; the `apply` command. Works end to end with a hand-written recipe. |
| **M3 Proposals** | Tokenizer, shapes, the shape/literal/category proposers, evaluation, filtering and deduplication, ranker; `ReviewSession` with all decisions and undo |
| **M4 Review CLI** | `init`, project discovery and config, the interactive `review`, the decision log. |
| **M5 Evaluation** | The `test` command; determinism and performance checks |
| **M6 Release** (optional) | Binaries for Linux and Windows on each git tag (e.g. with `dist` / cargo-dist); installation instructions in the README |

## 12. Definition of done

A change is done when these checks pass; each is a test or a CI job:

- The demo recipe reproduces the demo gold file: 160 rows, 100 % row accuracy, every gold column produced (`the_demo_recipe_reproduces_the_demo_gold_file`).
- The same input gives the same proposals (`proposals_are_deterministic`) and byte-identical output (`apply_output_is_deterministic`).
- The time budget of section 10 holds on 100 000 generated rows (the `#[ignore]` performance check, run by hand in a release build).
- fmt, clippy with `-D warnings` and the tests pass on Linux and Windows; core and CLI build with Rust 1.85, the GUI with 1.95; the licence check passes.

How many review decisions a person needs on real data is not measured by a test; it is judged on the analysts' own files.

## 13. Extension points: keep these possible, do not build them

| Later feature | Where it plugs in |
|---|---|
| GUI (egui) | Built: `splitter-gui`, see 14 |
| ML ranking (gradient boosting) | A `Ranker` implementation trained on the decision logs |
| LLM or other proposal sources | A `Proposer` implementation that returns regex candidates |
| Normalization chain editor, more ops (unit conversion) | New `NormalizeOp` variants, plus a UI |
| Fuzzy matching for typos (`Lenvo` → `Lenovo`) | A matching mode on `values` lists and a `fuzzy_map` op; both reuse the existing vocabulary and map formats |
| Logic across fields, lookup enrichment (`i7-12700K` → 12 cores) | New step types (`expression`, `lookup`) |
| A `model` step (a trained extractor) for fields regex + residual can't separate | New `Step` variant; only if real data proves it necessary, since it costs transparency |
| Dummies, count columns, overrides (keyed by the key column or the original value) | New `Step` variants, with a `format_version` bump and a migration |
| Git save/sync | A thin wrapper; project files are already text with stable IDs |
| SQL export | Translate steps (regex + simple ops) into DuckDB SQL |
| Data versioning | Raw inputs addressed by sha256 (already recorded in reports and logs) |

## 14. Implementation decisions

Decisions made while implementing, where the code deviates from or refines the sections above.

**Recipes**

- Step keys are checked against a list per step type, because serde's `deny_unknown_fields` does not work together with the flattened rule and provenance fields.
- `group` is optional: when it is missing, the value is capture group 1 if the pattern has one, else the whole match.
- `stats.signatures` stores the text signatures of the matched text (digits → `#`, letters lowercased, spaces dropped). `unrecognized?` fires when one of them occurs in the residual's signature.
- Inline tables (`range`, `origin`, `stats`) and the `normalize` list are written compactly so that a step reads as one block; the output stays byte-stable.
- `map` files are resolved relative to the project root (or the current directory outside a project).
- `has_header` stays in `[input]` so that every recipe still loads, but only `true` is supported: `has_header = false` is rejected as an invalid recipe, as columns are always named by the header row. Delimiter and encoding are detected from each file as before; a difference from the recipe's `[input]` is a warning.
- Encodings: UTF-16 little and big endian (`utf-16le`, `utf-16be`, Excel's "Unicode text") are detected by their byte order mark before UTF-8 and windows-1252, and decoded with `encoding_rs`; the output stays UTF-8. UTF-16 without a byte order mark is not detected.

**Field statuses**

- Values are deduplicated after normalization and the range check, in the order first found (a repeat passes its `corrected`/`unmapped` flags on): only several *different* values are ambiguous, `join` joins different values only, and `last` takes the value found last. The review's statistics (`ambiguous_rows`, uniqueness) count the same way, so the review and `apply` agree. **Output change for existing recipes:** rows such as `16GB / 16GB` or `Intel Core i7 (Intel vPro)`, which were `ambiguous` and empty, now get their value, and `join` no longer repeats a value.
- A value rejected by `range` whose text another step claims (e.g. `512GB` rejected by RAM, taken by SSD) counts as `not_mentioned`, not `out_of_range`.
- `range` reads numbers with the same reader as the column profile (`Amount::read`). A range the review sets or suggests stores the decimal mark most of the step's matched values show beyond doubt (`DecimalMark::of_column`), so `1.299` is 1299 in German notation and 1.299 in English, `1.299,00` is read, and `3.60` is no number in German notation. A range without `decimal_mark` (all recipes written before) keeps the old reading (a comma is decimal only without a point), so their output does not change.
- An ignored category proposal becomes an `ignore` step that keeps its `values` list (and with it the typo tolerance, the confirmed spellings and a narrowed vocabulary), so only the kept values are removed from the leftover text. Validation allowed `values` on `extract_value` steps only, so ignoring a category failed with an invalid recipe; flags still take no `values`.
- `unmapped` is an extra status for `map` lookups without a match when `default = "error"`.
- A non-empty residual is reported but is not a warning on its own.
- Two columns may take the same text (e.g. RAM `(\d+)\s?GB` and a step matching `16GB` whole). Apply counts, per pair of output steps, the rows where their matches overlap (`SharedClaims`, from `CompiledRecipe::claims`) and reports them as an `overlapping_claims` warning with up to five example rows. The review shows the same count on the proposal and on a manual rule (`PatternStats::shared_claims`, counted over the sample's counted rows); a proposal shown after a decision is measured again, so the note reflects the recipe as it is then. There is no confirmation dialog and no extra field status: both columns still get their values, and same-named columns stay rejected. Existing recipes write the same output; their reports may list the new warning.
- Warnings are typed (`Warning`, module `warning`): the report lists each as its `kind`, figures and English `message`, the CLI prints the message, the GUI words it in its language (`Texts::warning`). `--strict` and `splitter check`'s dry run still treat every warning as one, but the folder take-over (`FilePlan::columns_with_warnings`) asks `Warning::needs_review`: a different delimiter or encoding alone does not send a taken-over column back to a person.
- Records are cut or padded to the header's width (`HeaderRow` keeps its row, the names, the positions of the columns read, and the width of the header row, against which ragged rows are counted). Rows with more fields than the header are a warning (their extra fields are not written); rows with fewer fields are only counted, because many programs leave out empty fields at the end of a row. `CsvSource::source_records` carries each record's line and `RecordWidth`; `RaggedRows` counts them in `apply`, in `SourceProfile` (`inspect`) and in `FileColumns` (the GUI's file screen). The flag the review suggested to abort on ragged rows was left out: `--strict` already signals them.

**Proposals**

- The minimum support is max(20 rows, 1 %) but at most 5 % of the sample (and at least 2), so small samples still produce anchors and units.
- Tokens that belong to a variable numeric shape (`24C`, `7700X3D`) are left to the shape proposer and never become flags or category members.
- Category members are grouped greedily into cliques (every pair mutually exclusive, mean token index within 1.0 of each other) instead of connected components, which merged unrelated tokens through a shared partner. The token index replaces the relative position, which shifted with cell length.
- A number followed by a symbol unit (`15,6"`) captures only the number, like a letter unit.

**Review session**

- Edits (`edit_pattern`, `set_unless`, `set_range`, `set_on_multiple`, `set_missing_value`, `keep_values`) apply to the current proposal only; accepted steps are changed in the recipe file or undone and redone.
- Every decision, including skip, soft decline and naming the residual, is undoable; the session keeps a stack of states (recipe, soft declines, skip order).
- The residual hint requires that no single leftover value accounts for more than 50 % of the non-empty residuals, instead of a distinct ratio ≥ 0.3: catalogs repeat a small set of models across many variants, and the ratio rejected exactly the case the hint is for.
- A decision completes fully or not at all: `ReviewSession::decide` keeps a `Checkpoint` (state, undo history, the recipe as applied to the sample, queue, open proposal, decision count) and restores it on any error. The proposals are recomputed before the decision is logged, so a log entry is written only for a decision that took effect.
- Rows a column check points at (prepared steps) join the review's sample once each, and only when the even spacing missed them; `ColumnSample` keeps them last and knows how many there are (`counted_rows`). They are shown in the preview and their matches are marked, but coverage, uniqueness and the other `PatternStats` (and so the ranking and the `stats` stored as the drift baseline) count only the evenly spaced rows. A prepared proposal stays in the list while it matches any row, extra rows included.
- `ProposalDraft` (the open proposal with the user's edits) and `WorkingSample` (the sample with the recipe applied so far) carry the logic; `ReviewSession` coordinates them, records the decision log and keeps the undo history.

**Project**

- The default locale is `de-DE`.
- Every file the program writes (recipes, `checks.toml`, reports, `project.toml`, `.gitignore`, the split file, and the GUI's settings, practice files and crash report) goes through `ReplacingFile`: it is written to `.<name>.<process id>.partial` next to the target, synced to the disk and renamed over the target (`rename` replaces the target on Windows too); dropped before `replace`, the partial file is removed. `apply` puts the report in place before the split file, so a run that fails keeps the previous output and leaves no partial file. The decision log stays append-only, one write per record.

**CLI**

- `review` takes `--key-column` for new recipes, and `--column` may be left out when resuming. Without `--recipe` or `--name`, the recipe is named after the CSV file.
- Outside a project, `review` needs `--recipe PATH` and writes no decision log (it says so); inside a project the log goes to `log/`.
- The extra key `z` discards the edits of the current proposal. `e` and `m` show the statistics of a regex before it is used; `w`, `g` and `o` apply at once, and the screen shows the new statistics.
- When standard input is not a terminal, every key and every answer is read as one line. This keeps the loop scriptable and testable by piping answers into the binary.
- Undo covers the decisions of the running session; decisions saved by an earlier session are changed in the recipe file.

**Evaluation**

- Gold values and outputs are compared after trimming whitespace. Every gold column other than the source column is evaluated; a column the recipe does not produce counts as an empty output (and is marked in the report), so a missing step lowers the accuracy instead of being skipped. A gold column named like the residual column is compared with the residual.
- Mismatches carry the file line number (the header is line 1).

**Performance**

- Each sample token is analysed once per session (case-folded text, generic and anchored shape, anchor spelling); proposers only read these. The literal statistics are collected once per proposal round and shared by the literal and category proposers. Row sets are sorted vectors filled in row order, and candidates are measured in parallel.
- Measured with the `#[ignore]` check on 100 000 generated rows (release build, 4 cores): first proposal 0.46 s, recomputation after a decision 0.17 s, `apply` with 10 steps 0.82 s.
- Layer 1, measured with `#[ignore]` checks on 200 000 generated rows (release build, 4 cores): the rows of a reading with two rules 0.09 s, the changes, findings and characters of the whole file 0.47 s, the column fingerprints 0.19 s, the live count of a rule being written 0.21 s, and reading again and keeping the reading after **Add for this column** in a project 0.41 s. The page reads the file again on its own thread after every rule change, so typing stays responsive; adding a rule from layers 2 and 3 waits for the read, which stays under half a second at this size.
- Memory, measured the same way (peak resident size, 8.6 MB of CSV): about 35 MB after reading the file and drawing the 20 000-row sample, 380 MB at the first proposal, and no growth over a dozen further decisions. The analysed sample (about 130 MB: every token with its folded text, shapes and anchor) and the first round's match tables (about 150 MB, one per candidate) make up most of it; both are bounded by the sample size, not by the file. `ProposalEngine` keeps only the current round's match tables, so tables of candidates that are no longer proposed are dropped (later rounds settle around 350 MB).
- What is held in memory: `CsvSource` keeps the whole decoded text; a UTF-8 file is decoded in place, so the raw bytes are not kept beside it (loading an 86 MB file peaks at 89 MB instead of 172 MB); other encodings hold both only while decoding. `apply` reads records from that text and writes each output row at once, so the output is not held; with a key column it also keeps the set of key values to count duplicates. The GUI's file screen reads every column into memory once (`FileColumns`) to profile them.

**Dependencies**

- `toml_edit` (with its `serde` feature) reads and writes recipes and `project.toml`; it is needed anyway for the compact recipe layout, so the separate `toml` crate is not used.
- IDs are 12 hex characters from the standard library's randomly seeded `RandomState` instead of `uuid`; they need to be unique, not secret.
- `jiff` is built without its time-zone features: only UTC timestamps are written, and this keeps the bundled time-zone database out of the Windows binary.
- CLI integration tests run the built binary with `std::process::Command` (Cargo provides its path), instead of `assert_cmd` and `predicates`.
- Kept on purpose: `encoding_rs` (Windows-1252 decoding and, in tests, encoding), `sha2`, `thiserror`, `rayon` (the time budget relies on it), `anyhow`, `clap`, `console` and `tempfile`. Replacing any of them would mean noticeably more or harder code.

**GUI**

- `splitter-gui` is a separate binary on top of `ReviewSession`, so the CLI stays free of graphics libraries. It uses `eframe` with the OpenGL (`glow`) renderer instead of the default `wgpu`: 139 instead of 262 crates on Linux and a smaller binary. AccessKit (screen readers) is left out for now; it would add about 60 crates on Linux and can be switched on with eframe's `accesskit` feature.
- File dialogs come from `rfd` (native dialogs; on Linux through the XDG desktop portal). Paths can also be typed, dropped onto the window or passed on the command line.
- `Workspace` (project discovery or a plain folder, sampling, starting a review, apply, evaluation) moved from the CLI into core, so both front ends share it. Without a project the GUI saves the recipe as `<csv name>.toml` next to the CSV file; the project is looked up from the CSV file's folder, not the working directory.
- The review is a to-do list: the open suggestions (`ReviewSession::open_proposals`) on the left, any of which can be picked with `focus` (not a decision, so not logged as one and not undoable), and a Done part built from the recipe's steps plus this session's declines (`declined`). A step can be removed (`remove_step`, an undoable decision). The queue is recomputed after every decision, so items can vanish or appear; new ones are tagged, weaker ones folded away, and the count is shown as open/done rather than "n of m". Because an empty list does not mean the text is fully split, "name the leftover column" is a task in the list when the residual hint fires.
- Progress is the share of letters and digits in the sample covered by the recipe (`split_progress`), with the value after accepting the current proposal; it only grows with accepts and reaches 100 % once the leftover column is named. The row-based leftover share stayed flat until nearly every field was extracted.
- Proposers suggest a column name (`Candidate::suggested_name`): the unit of a number shape, the neighbouring word plus unit for a refined shape, the word of a flag; categories get none. The CLI pre-fills its prompt with it too. Column names are checked while typing (`check_column_name`).
- Layout: header with Review | Test | Apply tabs, the to-do list on the left, the proposal summary and decision bar at the top, the preview in the centre. The original text marks the proposal's match (highlight and underline) and the recipe's earlier matches (shade and italics), so neither relies on colour alone; `PreviewRow` carries both span lists. The preview can show spread rows, rows without a match or rows needing attention (`PreviewRows`). Settings that change a proposal sit in a collapsed "Refine" section with only those that fit the proposal kind; the raw regex is one level deeper.
- Single shares (coverage, uniqueness, fill rate, row accuracy) are small rings next to the number; comparisons (per-column coverage and accuracy, progress now and after accepting) are bars; to-do marks and step numbers are drawn too, because the default font lacks check and cross glyphs. All of it uses egui's painter, without a chart library. Explanations and full paths are tooltips; figures needed for the decision stay visible.
- Decisions have the CLI's letters as keyboard shortcuts while no text field has focus and no window is open. Accept is the one filled button; the hard decline is a quiet button that asks for confirmation. After a decision a toast names what happened and offers Undo for six seconds.
- Readability: slightly larger text, stronger "weak" text, a brighter accent in dark mode, and the system's light/dark setting.
- Navigation: every screen has a step bar along the bottom (`StepBar`, section 19): back on the left (Alt+↑), the move that finishes the step on the right (Enter while it is the recommended one), at most one secondary move, and a sentence on where things stand. Each screen builds it from its stage in one `step_bar` function: `StartTarget`, `FolderStage`, `FileStage`, and the review's open proposals. Headers only say what is open; decisions about one item stay next to it.
- Starting: the start card asks for a file or a folder (or offers the practice): one path field, filled by typing, pasting, dropping or **Choose file…** / **Choose folder…**; the step bar says what the path names (`StartTarget`), and its **Open** or Enter starts with it, so every way of choosing ends with the same step; the file screen then lists its columns as a to-do list. `FileChecks` (GUI) holds the file, its columns with their verdicts, and the recipe choice for the selected column; the core supplies the facts. Whether a column is to check or looks fine comes from the column check's suggestions (section 18); the earlier guess by parts per value over the first 1,000 records (`CsvSource::columns_by_parts`) was removed with it. `Workspace::own_recipe_path` names a file's recipe for a column `<file>`, else `<file>_<column>`, else `<file>_<column>_2`, `_3`, …; a name that holds a recipe for another column, or a file that does not parse, counts as taken, so columns whose names differ only in punctuation (`A B`, `A_B`) never share or overwrite a recipe; `column_progress` reads that recipe (open, started, finished = leftover column named), which stands in for a verdict when there is none. `RecipeShelf` lists the readable recipes in the project's recipes folder or next to the CSV, so recipes for the same column in other files can be offered; they are offered, not chosen, because the same column name in another file may hold other data. The CLI uses the same naming when `--column` is given without `--name`.
- Column checklist: a column is to check (suggestions or sent back, no verdict), looks fine (no suggestion, no verdict), in progress (split, not done), split (done) or kept. Keep (K) and Keep all for the columns that look fine record `keep`; Split opens the review with the chosen recipe, whose step bar has "Column done" (records `split` with `done = true` and selects the next column) and "Back to columns" (`done = false`, unless the column was done already; section 19). Reopen removes the verdict. Every verdict is saved to `checks.toml` and logged as `column_checked` right away; creating a project from the file screen carries the verdicts so far into it. `ReviewScreen` takes the `FileChecks` along and hands them back, so returning to the file needs no re-reading. Naming a column or recipe on the command line starts its review directly (`LaunchOptions`, clap with `try_parse`, so that help and errors appear in the window on Windows, where the GUI has no console).
- One output from several recipes: `ApplyJob::for_plan` takes one recipe per column, rejects two recipes for the same column and output columns that would be written twice (also against the input headers), and writes each recipe's columns after its source column (or at the end, per recipe). A single recipe is a plan of one, so its output and report format stay as before; `PlanReport::save` writes the old report for one recipe and the plan report otherwise. The file screen's "Write split file…" loads the recipes of the columns that are done (from the verdicts, else the file's own recipe) and shows them with the Apply form; columns in progress are named and left out. The review's Apply tab still applies its one recipe.
- Folder: `CsvFolder` (core) lists the CSV files directly in a folder (without `*.gold.csv`, sorted by name) with their `FileState` from the checklist: new (no entry), in progress (verdicts, not accepted), accepted or changed. Only accepted files are read, to compare their sha256, so listing a folder of unchecked files reads no data. `next_open` continues after the current file and wraps around; `summary` adds up the accepted files. The GUI's `FolderScreen` asks for a project before files can be opened. `SplitterApp` keeps the folder screen while one of its files (or a review in it) is open, so the file screen can show the breadcrumb, its step bar's back becomes "Back to folder", and accepting goes on with the next file; opening a file from outside the folder leaves the folder.
- `FilePlan` (core) loads the recipes a file's split verdicts name, by column, and reports which columns' recipes raise warnings in a dry run. `FolderFile::check` uses it to tell, without a person, what a file needs (`FileCheck`: accepted, in progress, unknown columns, ready, or review these columns); the GUI's takeover and `splitter check` share it, and `splitter apply <FOLDER>` uses it to rewrite accepted files. `check` reads only files that are not accepted (in full, for the dry run).
- Accepting (`FileChecks::accept`) needs every column settled, writes the split file with the recipes of the columns that are done to `Workspace::file_output` (named after the file, also for a single recipe, so that files sharing a recipe do not look alike), and records `accepted` and `file_accepted`. Acceptance counts only while the file's fingerprint matches.
- Taking over (`FileChecks::take_over_known`, when a file is opened without any verdict): the last accepted file in name order whose verdicts cover exactly the same columns gives its verdicts. `Workspace::dry_run` runs the plan into `io::sink()`; a recipe with warnings in its report leaves its column in progress (`done = false`). A kept column that expected its shapes is not taken over when the new file shows other shapes beyond the rare share (section 18, phase 4). Each taken-over verdict is saved and logged like a person's, and the status line names the file they came from; accepting the file stays a person's decision.
- Practice: the bundled processor list and its gold file are written to a `splitter-practice` folder in the system's temporary directory, emptied on every start, and reviewed like any file. `Tutorial` holds seven lessons, each learned by a `Moment` the review screen reports (accept, accept under another name, filter the preview, decline, undo, open a step, open the Test tab), in any order; lessons can be skipped. No progress is stored between runs, which would need a settings file.
- Widgets turn clicks into a `Command`; the screen executes it on the session, saves the recipe when the number of decisions changed and rebuilds a cached `SessionView` (editor buffers, vocabulary, preview, leftover statistics), so nothing expensive runs per frame. A changed regex is measured only when its text changes.
- Regex fields: `RegexField` (module `regex_field`) is the one text field for a regex. It draws a `RegexOutline` (module `regex_outline`), the components of a pattern with their brackets paired, numbered and measured in depth; `RegexTexts` explains each component. The outline is read by a tolerant reader rather than by `regex-syntax`, which gives up on a pattern with a missing bracket, the moment the colors matter most. It never decides whether a rule is valid, `evaluate_pattern` does; tests compare its brackets and group numbers with the `regex` engine on patterns cut off or changed at every character. It does not follow the option `x` (comments in a pattern).
- Languages: `Texts` (module `language`) holds every text of the interface as a field, one constant per language (`ENGLISH` in `language/english.rs`), and formats decimals with the language's separator. `Language` names the languages (`ALL`, ISO code, own name), reads locale spellings (`de`, `de-DE`, `de_DE.UTF-8`) and keeps the current one in a global, so any widget asks `texts()` without passing it around. Names that are the same in every language (window title, program name) are plain constants there. The start order is: `--language`, the settings file, the computer's language (`sys-locale`), English. `Settings` reads and writes `settings.toml` in the user's settings folder; a missing or broken file means the defaults. `Appearance` (module `appearance`) is the light or dark choice, `System` by default, kept as `appearance` in `settings.toml` and handed to egui as its theme preference; `ThemeColors` tunes each theme once at start (accent, the text on it, links, warnings, errors), and widgets take their colors from the visuals, so a highlight is `selection.stroke.color` on `selection.bg_fill` in both themes. The command-line help is shown in the language chosen before `--language` is read. `Counted` holds a noun's singular and plural. The review screen's header has two rows (file, column and recipe, shortened when narrow; then the tabs with Undo and Own rule), and the practice bar wraps its instruction, so longer German texts fit at the minimum window width.
- Typo tolerance: `Speller` (module `spelling`) holds the vocabulary word by word, folded (lower case, umlauts written out), and finds misspelled values in the text the exact pattern and `unless` left; limits come from `EditLimit`, the distance is a bounded optimal-string-alignment distance with an early exit. `CompiledRule::find` adds its matches with `corrected = true`; `FoundValue` carries that flag to `FieldOutcome`. `FieldStatus::is_worth_a_look` decides what the status column and the report's examples name. `MatchTable::corrections` counts misspellings in the sample; the draft lists them (`CorrectionEntry`), keeps unticked ones in `not_typo` and turns the ticked ones into `aliases` in `finished_step`.
- Errors: `SplitterError::problem()` (module `problem`) gives every core error a `ProblemKind` with a stable name, a summary, a `Location` and its `Fix`es; TOML files that do not parse carry a `TextPosition` (line and column). The CLI's `Failure` finds the core error in the `anyhow` chain and prints it like rustc (section 17).
- Notices (module `notices`): `StatusLine` keeps the last outcome of a screen's action; an error whose chain holds a core error becomes a `ProblemReport` shown as a card (`ProblemCard`, worded by `ProblemTexts` per kind and fix), any other error a card with its message. A card's fixes become buttons where the screen offers them (`show_offering` with `Offer`s, answered by a `Remedy`). `Toast` and `InlineError` live there too.
- Crashes (module `crash`): a panic hook records where a panic happened; `Crash::guard` runs each frame's drawing and turns a panic into the crash window instead of closing.
- File dialogs: `FileChoice` (module `file_dialog`) names what is chosen; `FileChoice::field` is a path field with Browse…, `FileChoice::button(label).hint(…).show(ui, start)` a button. An `OpenDialog` lives in egui's memory under the button's id while the dialog runs on its own thread (on macOS on the main thread); the thread hands over the outcome and wakes the window with `request_repaint`, and the button stays disabled meanwhile. `DialogFailures` is the process's `log` logger, listening to the dialog library only; its per-thread record tells a missing dialog (`DialogUnavailable`, reported in the status line) from Cancel.
- The review's work runs on the UI thread; with the measured times (under 1 s for 100 000 rows) a background thread would add more complexity than it saves. Profiling a file's columns reads every row of every column and takes seconds on large files, so it runs in a background thread (`BackgroundChecks`, section 18) and the column list fills in as columns are ready.
- The crate needs Rust 1.95 (eframe 0.38); core and CLI keep their lower minimum.

**Column check (layer 2)**

- Built in four phases as planned in section 18; what was decided differently is listed there under "Built in phase 3" and "Built in phase 4".
- `clean_spaces` reads a cell as its whitespace-separated words joined by one space (`str::split_whitespace`), so tabs and no-break spaces are cleaned as well as plain spaces, and the ends are trimmed. It is written to a recipe only when true, so recipes without it stay byte-identical.
- `splitter profile` prints the same views and suggestions as the GUI with English names (rule names as stored, e.g. `same_as_other_column`); the shapes column is as wide as the longest shape shown.
- Rules, views and their order come from the core (`ColumnProfile::views`, `Suggestions::for_column`); the GUI and CLI only word them, so both show the same findings for the same column.

**Reading and preparing the file (layer 1)**

- Built in five phases as planned in section 20; what was decided differently is listed there under "Built in phase 1" to "Built in phase 5".
- One reading path: `ReadingSettings` (with its `prepare` rules) is the only way a file is read, by `CsvSource` for profiles, reviews, the dry run and `apply`, and by `ReadingPreview` for the page. Layer 1's rules and a recipe's `normalize` are the same `NormalizeOp`.
- Where a reading comes from: in a project the confirmed reading of the file or its folder (`checks.toml`), outside one the reading confirmed in the window for the session, or for `apply --recipe` the recipe's `[input.reading]`; the CLI's flags win for one run.
- What is kept for later files: a recipe's `prepared_with` (the rules its column was read with) and an accepted file's `characters`. Neither stops a file; they lead to the offer **Add for this column** and to the note on new characters.

**CI and release**

- The repository uses SHA-256 object ids, which `actions/checkout` cannot fetch. The workflows check out with plain git in the object format of the triggering commit (64 hex characters → `sha256`).
- Releases are built by a plain matrix workflow (`.github/workflows/release.yml`) instead of cargo-dist: Linux x86_64 and Windows x86_64, each archive with `splitter`, `splitter-gui`, README, LICENSE and THIRD_PARTY_LICENSES, plus `SHA256SUMS.txt`. macOS is not built or tested: its runners were rarely available, and publishing waits for every build.
- The release's first job stops when the tag without its `v` differs from `workspace.package.version`, and generates THIRD_PARTY_LICENSES once with cargo-about (`about.toml`, template `about.hbs`) for every archive.
- Release notes: the first job also takes the section `## <version>` of `CHANGELOG.md`, and those below it up to the last tagged version, as `RELEASE_NOTES.md` and stops when they are missing or empty, so a version bump renames **Unreleased**. `CHANGELOG.md` says when which part of the version moves. The release is created with these notes followed by GitHub's generated ones; a release made on GitHub beforehand keeps its own notes and only gets the files. Only the archives (`splitter-*` artifacts) and `SHA256SUMS.txt` are attached.
- CI checks the minimum Rust versions (`cargo +1.85 check` for core and CLI, `cargo +1.95 check` for the GUI, both `--locked`) and the dependencies' licences with `cargo deny check licenses`. `deny.toml` allows exactly the licences the dependency tree needs; the other cargo-deny checks (advisories, bans, sources) are left out, as security alerts come from GitHub's Dependabot.

## 15. Plan: working through a folder

Status: all five phases are built (see 14).

### The idea

Open a folder and work through it like the review works through suggestions: files one after another, and in each file every column, until everything is checked. A column that is fine is kept with one key and the next one comes up; a column that needs splitting gets the usual review. A file is accepted when all its columns are decided, its output is written and the next file comes up. The same to-do pattern repeats on three levels: folder → file → column → suggestions.

### Principles

- **Only stop where a decision is needed.** Columns with one or two parts per value (IDs, prices, dates) are listed as "look fine" and kept together with one click; only text to split is gone through one by one.
- **An informed glance, not a rubber stamp.** Every column shows sample values, fill rate and parts per value next to the Keep / Split buttons.
- **The folder pass is mostly checking, not reviewing again.** A file with the same columns as one already done gets the known recipes; a dry run shows coverage and drift per step, and only columns that drift (fewer matches than when the step was made, beyond `drift_tolerance`) or have many rows without a match need a review.
- **Progress survives closing the window,** otherwise the ticks lose their meaning.
- **Where am I?** A breadcrumb with counts at every level, e.g. `Exports (3/12 files) › januar.csv (5/18 columns) › Bezeichnung`, and the to-do panel reused on each level.
- **"Next" is the default, never a rule.** Any file or column can be picked out of order.
- One recipe still splits one column (multiple source columns per recipe stay out of scope, see 2); a file is split by a *plan* of several recipes.

### Domain

- `ColumnVerdict`: `Keep` or `Split { recipe }` (a recipe name; the file's own recipe or a reused one), plus `done` for a split column once the person says so.
- `FileChecklist`: per file the verdict for each column, the file's fingerprint when it was accepted, and the output written. A changed fingerprint turns an accepted file back into "changed".
- `CsvFolder` (planned as `FolderChecklist`): the CSV files directly in the folder (without `*.gold.csv`; subfolders such as `out/` are not listed) with their state: new, in progress, accepted, changed. The states come from `checks.toml` in the project; the folder itself is not stored.
- `FilePlan`: the recipes that split a file, in header order, checked together: every output column name unique across recipes and not already a header.
- Decision log: the events `column_checked` and `file_accepted` (with the fingerprint), so the audit trail covers what was checked and found fine, not only what was split.

### Phases (each one shippable)

1. **Done:** column guess from the first 1,000 rows, file's own recipe per column, recipes for the same column offered, command-line start.
2. **Done: column checklist in a file.** The start card's column step becomes a file view: on the left the columns as a to-do list (text to split first, "N columns look fine" folded, with Keep all); in the centre the selected column with sample values and Keep (K) / Split (Enter) / Use recipe…. Split opens the review; its header gets "Column done", which marks the column and returns to the file view with the next column selected. Core: `ColumnVerdict`, `FileChecklist`, saving and loading, the two decisions. Size: medium.
3. **Done: one output from several recipes.** Core: a plan (built as `ApplyJob::for_plan`) and an apply that runs each recipe on its column and writes one file with all new columns, each placed after its source column; one report with a section per recipe. The file screen writes the plan ("Write split file…"); CLI: `splitter apply data.csv --recipe a.toml --recipe b.toml`. Size: medium; the biggest change to the core.
4. **Done: folder queue.** Open a folder (start card or `splitter-gui <folder>`). Listing reads only file names, and the content of accepted files to see whether they changed, so a large folder opens at once; a file is read in full only when it is opened. Files with known columns get the known recipes and a dry run over the whole file (under a second for 100 000 rows); clean ones can be accepted right away, writing the output. Breadcrumb and counts on every level; a short summary when the folder is done (files, columns kept, columns split, rows written). Size: large.
5. **Done, for automation:** `splitter check <folder>` (states and drift, exit code for CI or scheduled jobs) and `splitter apply <folder>` (writes the output of every accepted file whose fingerprint still matches).

### Decisions

1. The checklist lives in the project (`checks.toml`); folder review needs a project and offers to create one in the folder. A single file can be checked without a project, but the verdicts are not saved.
2. Accepting a file writes its output and report right away.
3. Known recipes are taken over for a file with the same columns when the dry run is clean.
4. Columns that look fine are kept with one click per file (Keep all), not silently.

## 16. Plan: typo-tolerant categories and a German interface

Status: phases 1 to 3 are built (see 14).

### Typo-tolerant categories

**Today.** A category step holds a list of canonical spellings (`values`), compiled to one regex and matched case-insensitively. `Lenvo` matches nothing: the row is `not_mentioned` or `unrecognized?`, and the person has to add the misspelling by hand.

**Goal.** The program recognises misspellings of known values, maps them to the canonical spelling and says so, both in the review and in every apply. Nothing is corrected silently.

- **Matching.** After the exact regex, words that matched nothing are compared with the vocabulary by edit distance (Damerau–Levenshtein: insertion, deletion, substitution, swap of neighbours). Limits by length, so that short codes are never "corrected" (`HP` must not become `HQ`): words under 5 letters need an exact match, 5–8 letters allow 1 edit, 9 and more allow 2. A correction is only made when exactly one vocabulary value is nearest; a tie is left alone. Multi-word values (`Windows 11 Pro`) are compared word by word.
- **German spelling equivalences in the data.** `ä/ae`, `ö/oe`, `ü/ue` and `ß/ss` count as equal, not as edits (`Kuehler` = `Kühler`), independent of the interface language. They are part of typo tolerance, so a recipe with `typos = "off"` keeps its output.
- **Words with digits** (`i5-1335U`, `16GB`, `Win11`) are never corrected: one edit there is another product.
- **In the recipe.** A setting on the rule, `typos = "auto"` (the limits above) or `"off"`, default `"auto"` for new category steps and `"off"` for existing recipes, so old recipes give the same output. Values the person confirmed in the review are written out as `aliases = { "Lenvo" = "Lenovo" }`, so the recipe shows every known misspelling and exact aliases stay exact.
- **Field status.** A new status `corrected`: counted as a match for coverage, but listed with examples in the report, named in the status column (`Marke:corrected`) and in the preview filter ("Corrected typos"), so a wrong correction is easy to spot. It is not a warning, so a folder take-over is not stopped by it. A per-step count goes into the apply report and the summary.
- **In the review.** The category proposer drops values that are misspellings of a more frequent one, so they are corrected instead of becoming values of their own. The figures show the number of corrected rows; the Refine section lists each correction (`Lenvo as Lenovo (2)`) with a checkbox; unticking one keeps that word out (`not_typo` list in the rule). On accepting, the ticked corrections become `aliases`. The CLI review shows the same list in a "Typos" line.
- **Cost.** Distances are computed once per distinct unmatched word, not per row; 100 000 rows stay within the time budget (`apply` < 3 s).
- **No dependency.** The distance is about 30 lines of code; the `strsim` crate would do it too, but it is not needed.
- Later, not in this plan: the same tolerance on `map` tables (`fuzzy_map`, see 13) and on value steps.

### Languages

**Goal.** The interface can be shown in any language; English and German ship now. Adding a language is one file with its texts and one line naming it.

- **Texts per language.** The GUI's texts (today about 280 constants in `messages.rs`) become fields of one struct, `Texts`, with one value per language (`english.rs`, `german.rs`). A text missing in a language is a compile error, not a gap in the window. Counted nouns have a singular and a plural (`rows.of(1)` → "1 row" / "1 Zeile"). Sentences are put together from parts chosen so that the order works in both languages ("3 von 4 Spalten geprüft"); a language whose order differs would turn such a sentence into a small function.
- **Numbers** follow the language: `96.2 %` / `96,2 %`. Whole numbers stay without grouping, as today.
- **Choosing.** The first start uses the computer's language if it is one we have, else English. A language picker sits on the start card; the choice is kept in a small settings file in the user's settings folder (`%APPDATA%\splitter\settings.toml`, `~/Library/Application Support/splitter/`, `~/.config/splitter/`). `splitter-gui --language de` overrides it once. The same settings file can later keep the practice progress (see 14).
- **What stays English.** File formats and their keys: recipes, `checks.toml`, logs and reports (`not_mentioned`, `keep`), because other tools and other people's computers read them. The GUI shows translated labels for them (`Texts::field_status`, `proposal_kind`, `step_kind`, `on_multiple_mode`). Error messages and report warnings that the core writes stay English in the first step; translating them needs structured warnings (a later step).
- **German wording.** Translated by me, then reviewed by a native speaker before release. Terms follow what analysts say: Spalte, Zeile, Rezept, Vorschlag, Restspalte (residual), Goldstandard-Datei.

### Phases (each one shippable)

1. **Done: texts per language, English only.** `Texts`, number formatting, settings file, language picker with one entry. No visible change except the picker. Size: medium (mechanical, touches every screen).
2. **Done: German.** `german.rs` with all texts, the tutorial, the labels of statuses and proposal kinds; check in the window that German texts fit (they run about a third longer). Size: medium.
3. **Done: typo-tolerant categories.** Core matching, `corrected` status, aliases and `not_typo`, proposer folding, report counts; GUI Refine list and preview filter; CLI summary. Texts written in both languages from the start. Size: large.
4. **Optional:** the CLI in German (`--language`), translated warnings, `fuzzy_map`.

### Open questions, with proposed answers

1. **Order.** Proposed: languages first (phases 1–2), then typos. The two are independent: typo matching works on the words in the data, whatever language the interface shows. Only the typo feature's new labels in the GUI ("corrected", the list of corrections) would be written in both languages once instead of translated afterwards.
2. **Typos on by default?** Proposed: on for new category steps, off for existing recipes (same output as before until the person turns it on).
3. **Texts as Rust structs or as translation files (TOML) loaded at start?** Proposed: Rust structs. A missing or misspelled text is caught when building, sentences can order their numbers freely, and no new dependency is needed. Files would let a translator add a language without building, at the price of runtime gaps and a placeholder syntax.
4. **The computer's language.** Proposed: the small `sys-locale` crate (no further dependencies). Reading `LANG` alone misses Windows and apps started from the macOS Finder.
5. **The CLI.** Proposed: English for now; scripts and CI logs read its output. German later with `--language` (phase 4).

## 17. Plan: file dialogs and error messages

Status: built (see 14), released with 0.4.0.

### The idea

Every message that something went wrong answers three questions, the way Rust's compiler does: what happened, where, and what to do now. The interface shows the answer at the size it deserves: a wrong input next to its field, a failed action as a card with its fix as a button, a warning that blocks nothing, a success as a short note. Nothing fails silently.

### File dialogs

**Today.** Browse…, Open folder…, Other file…, Other folder…, Create project… and the recipe's Open… / New as… open the system's dialog (`rfd`). On Linux it asks the desktop portal, then `zenity`; when neither is there it returns nothing, exactly like Cancel, so the button seems dead. While a dialog is open the window does not draw, and some desktops call it "not responding".

**Goal.**
- **Cancel and failure are told apart.** The dialog library logs why it could not show a dialog; a small logger catches that per thread. It warns when it moves on to another way (portal → zenity), so only an error after its last warning counts: a dialog that returns nothing after such an error is a failure, reported with its fix (install `xdg-desktop-portal` or `zenity`, or type the path) and the library's reason in the details.
- **The window keeps drawing.** The dialog runs on its own thread (on macOS on the main thread, which the system requires); its button is disabled and shows that a dialog is open until it returns.
- **Typing a path always works**, also for folders: the start card's field takes either, and Open (or Enter) opens it.
- One widget for all of them (`FileChoice`: what is chosen, the button, the field), so every dialog behaves the same.

### Error messages

**Model.** One type in the core, `Problem`:
- `kind`: a stable short name (`file_not_found`, `file_in_use`, `unknown_column`, `file_syntax`, …), used in the details, the docs, the log and the CLI;
- `summary`: the problem in plain words;
- `location`: a file (with line and column for a syntax error), a line of the input, a column or a regular expression;
- `fixes`: what to do, as values (`Retry`, `CheckPath`, `CreateProject`, `CorrectFile`, …) that the GUI turns into buttons and the CLI into `help:` lines;
- `cause`: the system's or the parser's own message.

`SplitterError` gains `problem()`, so every error the core already raises gets a kind, a summary and its fixes. Because a problem is data and not a finished English sentence, the GUI shows it in its language; the CLI stays English (see 16).

**CLI.** Like rustc:
```
error[file_syntax]: the file has a syntax error
  --> recipes/notebooks.toml:3:5
  = cause: extra `=`, expected nothing
  = help: correct the file at that position, or restore it from a backup
```
`note:` lines say what the command was doing (`while reading januar.csv`); errors that are not a problem of the core (a missing option) keep the plain `error: …` form.

**GUI.**
- **Inline** (wrong input): red text under the field, as today; the action stays disabled with the reason in its tooltip.
- **Card** (an action failed): the summary in bold, one line with the fix, the fixes as buttons, and a folded **Details** section with the kind, the location, the causes and a **Copy details** button. It stays until it is dismissed or the problem is solved.
- **Warning** (the work goes on, someone should look): yellow, with a button that leads to the rows in question (**Show rows** opens the preview with the matching filter).
- **Note** (it worked): disappears on its own, with Undo where possible.

**Problems worth their own fix**, from what analysts run into:
- the output file is open in another program (Windows locks it): Retry, Save as…;
- the text looks like the wrong encoding (`Ã¤` instead of `ä`): choose the encoding;
- a column of the recipe is missing in the file: choose another column, or the file's own recipe;
- a recipe or `checks.toml` cannot be read: file, line and column, and what the parser expected;
- a folder outside a project: create the project;
- saving a recipe fails: the recipe stays in memory, Retry or Save as…;
- the program crashes: a window with the details and where the log is, instead of closing.

**Built in phase 4.** Each fix is a line of the card; where the screen can carry it out, the line has a button (`Offer`: a plain action, or a file to choose). What became of the list:
- a file that is open in another program (`file_in_use`, Windows' sharing violation) or cannot be written: the Apply page offers **Try again** and **Other file…**; the CLI prints the same advice as `help:` lines;
- text converted twice (`garbled_text`, a warning): found when every special character turns into valid UTF-8 once the text is written back as windows-1252, which ordinary German text never does. The file screen offers **Read repaired**, which reads it with the new encoding `utf-8-twice`; the CLI warns and names `--encoding utf-8-twice`. Plain wrong encodings need no fix: detection falls back to windows-1252 when the bytes are not UTF-8;
- a missing column (`unknown_column`) names the column, and the GUI only offers the file's columns;
- a recipe that does not parse (`file_syntax`) names file, line and column, in the CLI and on the file screen's recipe line;
- a folder outside a project (`no_project`): `splitter check` says how to create one; the GUI's folder screen already offers Create project here;
- saving a recipe fails: the review keeps the recipe, offers **Try again** and **Other file…**, and does not leave until the recipe is saved;
- a crash: a panic while drawing is caught; the window shows what happened, writes `crash-report.txt` beside the settings, offers Copy details, Quit and **Back to the start**.

**Built in phase 3.** The card shows the summary in the interface's language, the location, the cause as the system gave it and a **What to do** line; **Details** holds the error code, what was being done and **Copy details**, which copies the report in English (as the CLI prints it), for a web search or a bug report. Fix buttons came with phase 4. The apply report's **Show rows** lists the first rows of each status worth a look (the report file and the status column name all of them), instead of leading to the preview, which only filters the open proposal.

**Silent failures** are bugs: places that turn an error into an empty result (`unwrap_or_default` in the GUI) show a problem instead.

### Phases (each one shippable)

1. **Done: file dialogs.** Cancel versus failure, the failure with its fix, dialogs off the UI thread, folders typed into the start card. Size: small.
2. **Done: `Problem` in the core and the CLI.** Kinds, summaries, locations and fixes for the existing errors; rustc-style output. Size: medium.
3. **Done: error cards in the GUI.** Card with fix buttons and details, warnings with Show rows, both languages; the silent failures found. Size: medium.
4. **Done: problems with their own fix.** The list above, one by one, each with a test that provokes it. Size: medium.

### Decisions

1. **Error codes** are short names, not numbers: they say something on their own and stay stable when errors are added.
2. **Fixes are values, not text**, so a fix can be a button in the GUI and a sentence in the CLI from the same source.
3. **No new dependency** for the dialogs: the logger uses the `log` crate the dialog library already brings.

## 18. Plan: judging a column with a profile (layer 2)

Status: all five phases built, released with 0.5.0: 1 (core profile), 2 (rules, prepared steps, `splitter profile`), 3 (GUI layer 2), 4 (wiring) and 5 (README, section 14, CHANGELOG). A throwaway egui prototype rendered the screens (German texts, generated data); it is not part of the repository.

### The three layers

1. **File**: pick one file of the project (folder screen).
2. **Column**: judge each column of the file: keep it or modify it (file screen). This section redesigns this layer.
3. **Values**: divide one column's entries (review screen: Review, Test, Apply).

A narrow **layer rail** at the very left of every screen, left of Progress / To check / Done, always shows the three layers with the current one highlighted and the file and column names filled in. A layer already reached can be clicked to go back to it.

### Principles

- **Ground truth is always visible.** The column's values sit next to every analysis, with row numbers, over all rows, scrolled virtually with a scroll bar that is always shown and a "rows x–y of n" note. When the statistics are wrong, the data still shows the truth.
- **Inform first, suggest a little.** Graphs give the overview so the analyst finds patterns the program cannot name. A short list of suggestions is the smart part: only findings above a fixed strength, as many as fit without overloading (about six), the rest counted behind "show".
- **No domain knowledge.** The program reports only structure (shapes, parts, positions, lengths, counts), format (number and date notation such as German decimals with €, currency symbols, encodings, whitespace) and facts across columns of the same row ("equals column Artikel"). Never meaning: no "brand", "RAM", "free accessory". Names of new columns come from the analyst in layer 3 or from the column's own name plus a generic suffix.
- Every number in a graph is a door: clicking a bar, histogram column or strip block filters the value table to exactly those rows; the filter shows as a chip with ×, clicking it again or × shows all rows again. Matching parts of a value are highlighted.

### Screen of layer 2

- Left: layer rail, then the column list as today (Progress, To check with "n suggestions" per column, Looks fine, Done).
- Middle: the selected column's values (row number, value with visible whitespace: `·` for an extra space).
- Right: one **view** at a time. Above it ‹ and › (also ← →) and one dot per view. A view with findings has an orange dot and comes first; quiet views have grey dots. Opening a view ticks its dot. Views are not a checklist of their own and never block a decision; the decision bar says "3 of 6 views seen".
- Bottom: the suggestions (at most about a third of the window height, scrolling) and the decision bar.
- Each suggestion: what was found, a few example values, the rule that found it, a link to its view ("see Shapes"), and a two-way answer already set to a proposal (e.g. *Leave* / *Move to column "Preis Hinweis"*). Answers decide the primary button: any change makes **Modify → layer 3** primary, none makes **Keep (K)** primary. Keep offers "expect this in the next files too".
- The step to layer 3 is prominent: a large primary button naming the destination ("Weiter zu 3: Werte aufteilen ›", Enter), and the chosen changes arrive there on the to-do list. With nothing to change it reads "So lassen, nächste Spalte ›" (K), with a small "Doch aufteilen…" beside it. The rail's third step shows "n Änderungen bereit" or "nichts zu ändern".

### Views (each generic)

| View | Shows | Click filters |
|---|---|---|
| Shapes | digit runs as 9, letter runs as a; rows per shape; rare shapes orange | rows of a shape |
| Distribution | for numbers: histogram (log), quartiles, zeros and outliers beyond 3 × IQR orange, "n values not a readable number" | rows in a bin |
| Position in file | 60 blocks over all rows, blocks with marked rows orange, clusters named | rows of a block |
| Frequent values | top values with counts | rows with a value |
| Characters | extra or double spaces, no-break spaces, control characters, encoding damage, the delimiter inside values; passed checks with a tick | rows with the issue |
| Parts | tokens sorted into word, letters and digits, number with suffix, number with n digits, bracketed text; share of rows; rare kinds (< 5 % of rows) orange | rows containing a kind, kind highlighted |
| Spellings | frequent words and rare words that differ only in case or one letter (synonyms are not detectable and not attempted) | rows with a spelling |
| Length | characters per value | rows in a length range |

### Suggestion rules (the whole catalogue; each is generic)

| Rule | Fires when | Proposal |
|---|---|---|
| Rare shapes | values whose shape covers < 0.3 % of rows; mentions a block if most sit together | move them to a column "‹name› Hinweis" |
| Zero amounts | numeric column with values equal to 0 | treat as empty |
| Same as another column | a token equals another column's value in the same row in most rows where it appears | leave out of the leftover text |
| Spelling variants | rare case or one-letter variants of a frequent word | unify the spelling |
| Extra whitespace | double, leading or trailing spaces | clean up spaces |
| Bracketed tail | bracketed text at the end of some values | own column |
| Placeholders | values like `-`, `k.A.`, `n/a`, `NULL` in an otherwise typed column | treat as empty |

The suggestion shows its rule's name so the analyst sees why it fired.

Why the suggestions are general: no rule knows what the column is about. Each one counts a structural fact (a shape, a part kind, a token equal to another column, a one-letter difference, a space) and fires above a fixed strength. A text in the suggestion such as "7-digit number" or "number with suffix" is the part kind's generic name filled in with the count; the example values are taken from the rows. On a column of addresses, measurements or product names the same rules give "Zahl, 5 Ziffern" or "Text in Klammern" instead. A rule that cannot be stated this way does not belong in the catalogue.

Narrow windows: below about 1,100 pixels the layer rail shrinks to its three numbered badges (names in the hover text), so the values keep their width. The decision bar's sentence wraps above its buttons.

### Domain (core)

Two new modules in `splitter-core`, both free of any GUI type, so the CLI and tests use them too.

- `profile/`: the **column profile**, built once over every row of one column (`mod.rs` with the profile, its views and `RowFilter`; `distribution.rs` amounts and lengths; `shapes.rs` shapes, frequent values and positions; `parts.rs`; `writing.rs` characters and spellings).
  - `ColumnProfile { column, values, shapes, parts, amounts, positions, characters, spellings, lengths, frequent }`: computed by `ColumnProfile::of(column, values, delimiter)` or `CsvSource::column_profile(column)`. Each field is a value type that knows its own view: `ShapeTally`, `PartTally`, `AmountSummary` (only when at least half of the filled values read as numbers), `PositionStrip` (of the rows with rare shapes), `CharacterChecks`, `SpellingGroups`, `LengthTally`, `FrequentValues` (top 20 and placeholder candidates). Each one answers `has_findings()`, and `ColumnProfile::views()` returns the available views with findings first, so the order comes from the profile, not from the screen.
  - `PartKind`: word, number with n digits, number with separators, number with suffix, code (digits mixed with letters or symbols), symbols, bracketed text. A token's kind comes from its characters only.
  - `Amount::read(text, mark)`: reads a number in German or English notation with an optional currency symbol (format knowledge, allowed). `DecimalMark::of_column` decides the mark once per column from values that show it beyond doubt (comma when none does), so `1.299` reads as 1299 in a German column; groups of thousands must have three digits, otherwise the value is not a readable number. `step.rs` keeps its own simpler reading for value ranges.
  - `RowFilter`: what a click on a graph or a suggestion's "see …" means (shapes, a part kind, a bracketed tail, values, a block of rows, a set of rows, an amount filter, a length range, spellings, character issues; one click is a set of one). `matches(row, value)` and `marks(value) -> Vec<Span>` give the rows to show and the parts to highlight. The GUI only holds the current `RowFilter`; it never decides itself which rows match.
  - The existing `csv_source::ColumnProfile` (filled rows only) is renamed `ColumnFill`, so the name means one thing.
- `suggestion.rs`: the **rule catalogue**.
  - `Rule`: one variant per rule in the table above, each with a stable name (`rare_shapes`, …), its view, its thresholds as named constants, and `fn find(&ColumnProfile, &RowContext) -> Option<Suggestion>`. `RowContext` holds the other columns' values of the same rows, for "same as another column" (`RowContext::of_source`).
  - `FileColumns::read(source)` reads every column of a file once (the values shared, not copied, between the columns' contexts); `check(column)` gives a `ColumnCheck { profile, suggestions }`. The GUI profiles a file with it.
  - `Finding`: what the rule found, as data (rare shapes and their cluster, a part kind, the other column and a pattern, spelling aliases, placeholder values); the GUI and the CLI turn it into text in their language.
  - `Suggestion { rule, finding, filter, rows, strength, examples }`: `filter` is the `RowFilter` behind "see …".
  - `Suggestions::for_column(profile, context)`: all rules, sorted by strength, at most `SHOWN` (6) shown, the rest counted.
  - `Suggestion::action(column, suffixes) -> SuggestedAction`: what a click adds (next section). `ColumnSuffixes` holds the words for new columns ("Hinweis", "Klammer" in German), passed in by the interface.
- `ColumnVerdict::Keep` gets an optional `expected: Vec<String>`, the common shapes of the column when it was kept with "expect this in the next files" (`ShapeTally::common_shapes`, checked with `ShapeTally::meets`). It is read with a serde default, so existing `checks.toml` files stay valid. Taking over checks for the next file compares its shapes and sends the column back to "To check" when new shapes cover more than the rare-shape threshold.

### Deciding from the column list (added with 0.10.0)

Each row has one small button at a fixed place: a tick leaves an open column as it is, an arrow reopens a done one (`FileScreen::quick_decision`, `FileChecks::tick`). The open column stays open unless it is the one ticked. Dragging a column from open to done was considered and left out: "done" can mean kept or split, so a drop would need a question, and it is hard to discover and to use without a mouse.

### What a click on a suggestion does (rebuilt with 0.9.0)

The first version pre-set an answer per suggestion and carried the changes to layer 3 as prepared steps, to be accepted there. Users could not tell when a choice took effect, and columns already checked showed no suggestions. Now:

- **Nothing is pre-set, a click applies.** Each suggestion asks one question that names the change and the step it goes to. **Add** applies and saves it at once; the same place then shows what was added, with **Undo**.
- **The saved rules are the state.** What was added is read from the reading (`ReadingSettings::rules_only_for`) and the recipe (`SuggestedStep::added_to`), so it is there again after reopening, and there is no second record to disagree.
- **A card keeps its place.** Cards stand in the fixed order of `Rule::ALL`; `Rule::behind` finds the rule a saved preparation came from. The button under the mouse therefore stays the one of the same finding, and everything one click added is one card with one undo.
- **Undo reaches the folder.** While only one file of a folder was worked on, the folder's reading follows that file (`Checklist::confirm_reading`), so an undone rule does not come back with the next file.
- **Always visible**, with its count, also for kept and split columns and when nothing was found.

| Rule | Added to |
|---|---|
| Extra whitespace, placeholders, zero amounts, spelling variants | layer 1: preparation rules scoped to this column. They run before splitting, so the original column in the output is clean as well. Placeholders and zeros are replaced as whole cells, spellings as whole words |
| Rare shapes, bracketed tail | layer 3: extract value into "‹name› Hinweis" or "‹name› Klammer" |
| Same as another column | layer 3: ignore, so the text is only left out of the leftover text. Not layer 1: the pattern may also match a number that differs from the other column, and a preparation would delete it silently |

**Splitting is no suggestion**: it is layer 3 itself. `ColumnProfile::packed_part` marks such a column ("can be split"), keeps it under To check, and makes layer 3 the prominent button; layer 3's proposals for that part kind come first (`ProposalEngine::prefer`).

Code: `Suggestion::action(column, suffixes)` gives a `SuggestedAction`, either `Prepare(rules)` or `AddStep(step)`. `FileChecks::take` and `take_back` apply it and undo a step, `prepare_without` undoes a preparation rule. `suggestion_panel.rs` draws the cards, `recipe_choice.rs` the choice of another recipe, which moved to layer 3; the key column moved to layer 1 (`ReadingSettings::key_column`). A review that is left with nothing decided leaves no recipe behind and the column open. Measured on 200,000 rows (release build): a click takes about 0.36 s in layer 1 and 0.26 s in layer 3.

The phases and "Built in" notes below describe the first version where they mention prepared steps and answers.

### GUI

- `file_screen.rs` is rebuilt around the new layout: column list, value table, views panel, suggestions and decision bar. Drawing the eight views moves to a new `profile_view.rs` (graphs and their click-to-filter), so neither file grows past about 600 lines.
- `LayerRail` (in `widgets.rs`) on the folder, file and review screens: three numbered steps, the current one filled, reached ones clickable (Datei → folder or start screen, Spalte → file screen, Werte → disabled until a column is opened). Below about 1,100 pixels of window width it shows only the numbered badges.
- The value table: `ScrollArea::show_rows` over the filtered row indices, solid scroll bar always visible, "sichtbar x–y von n", row numbers, visible whitespace.
- Keys: ← → views, K keep, Enter to layer 3, Esc clears the filter.
- All texts in `language/english.rs` and `german.rs`; rule names and part kinds are translated like the existing status labels.
- Profiles are computed in a background thread when a file opens, column by column in list order; the column list shows "…" until a column's profile is ready. A column goes to "To check" when it has at least one suggestion, otherwise to "Looks fine". This replaces the parts-per-value guess.

**Built in phase 3.** `column_inspection.rs` holds `BackgroundChecks` (the thread and its channel; `FileChecks::receive_checks` takes what arrived each frame, `wait_for_checks` blocks for the practice file) and `ColumnInspection`, how the analyst looks at one column: the views and which were seen, the current `RowFilter` and its rows, the answers, "expect these shapes". `FileColumn` carries its inspection; `FileChecks::keep` stores `Keep { expected }` from it, and splitting passes its prepared steps to `start_session`. `column_page.rs` draws the value table, the views panel, the suggestions and the decision bar; `profile_view.rs` the eight views; `graphics.rs` the bar list, column chart, position strip and view dots; `LayerRail` sits in `widgets.rs`. The texts of layer 2 are a struct of their own (`ColumnCheckTexts` in `language/column_check.rs`, with `Template` for sentences whose word order differs between languages). Until the analyst picks a column, the screen moves on from a column whose profile turns out fine. Differences from the plan: the distribution chart is linear (single rows still show as a sliver), the rail's Values step is not clickable from layer 2 (the primary button leads there), and from the review only the Column step leads back. Measured on a generated 200,000-row file with five columns (release build): the file opens at once, the first column was ready after 2.5 seconds and all five within 15 seconds; scrolling the value table stays smooth because only visible rows are laid out.

**Built in phase 4.** `ReviewSession::suggests_ignoring` tells whether the open proposal is a prepared step that removes text (`PreparedStep::ignores`); the decision bar then fills **Ignore** instead of **Accept** and puts it first, and the headline marks every prepared proposal "from the column check" (hover: the rule). A prepared step is named by the text its pattern takes from the suggestion's examples (`4960229 | 2115938`), no longer by the whole values. Take-over: `FilePlan` also holds the kept columns' expected shapes, and `columns_to_review` returns `ColumnToReview { column, warnings }`: split columns whose dry run needs review, with those warnings, and kept columns whose shapes fail `ShapeTally::meets`, with `Warning::UnexpectedShapes` (the new shapes as the views write them, up to five, and their rows). `FileCheck::NeedsReview` carries these, so `splitter check` prints the reasons under the file. The GUI takes over no verdict for such a kept column and marks it sent back (`FileColumn::is_sent_back`): it is listed under To check as "look again", whatever its own suggestions, and the status line words the reasons. Answers are logged with `DecisionLog::suggestion_answered` (section 8) from `FileChecks::keep` and after `start_session`; `Suggestion::keeps_proposed_answer` gives `pre_set`. Checked in Xvfb at 1,360 × 900 and 960 × 640 in English and German; at 960 the review's header and proposal headline overlapped the buttons on the right, so both now place the right-hand part first and shorten or wrap the rest.

**Built in phase 5.** The README describes the three steps, the column check and `splitter profile`; section 14 and the architecture and CLI sections name what was built; `CHANGELOG.md` lists the changes since 0.4.0 and is the source of a release's notes (section 14, CI and release). The parts-per-value guess that layer 2 replaced was removed from the core, and `splitter profile` lines up its shape counts.

### Phases (each one shippable)

1. **Core profile.** `ColumnProfile` and its tallies, `PartKind`, `Amount`, `RowFilter`; the rename to `ColumnFill`. Tests on seeded generated columns (prices, mixed text, IDs, dates, an empty column, a column of one repeated value) check counts, filter results and highlight spans. Size: medium.
2. **Core rules and verdicts.** `Rule`, `Suggestion`, `Suggestions`, `PreparedStep`; `ColumnVerdict::Keep { expected }`; `clean_spaces`; prepared steps in `ReviewSession::start`. Tests: every rule fires on its own case and stays silent on clean columns; a false-positive test runs all rules over a set of clean columns and expects no suggestions. CLI: `splitter profile data.csv --column Preis` prints the views as text and the suggestions with their rules, so profiles can be checked without the GUI and in CI. Size: medium.
3. **GUI layer 2.** Layer rail on all screens, value table, views with dots and click filters, suggestions with pre-set answers, decision bar with the prominent step. English and German texts. Checked with screenshots in Xvfb at 1,400 × 940 and 960 × 640, and a 200,000-row file (profile time, scrolling). Size: large.
4. **Wiring.** Change answers arrive as prepared steps in layer 3; "expect in next files" is stored and checked when a folder's next file takes over the checks; decision log events for suggestion answers (`suggestion_answered` with rule and answer, values as set by the privacy setting). Size: medium.
5. **Docs and release notes.** README sections for layer 2 and `splitter profile`, section 14 updated, version bump only when asked.


**Built in phase 4.** The README names the step bar once, in its own bullet, instead of with every button; section 14 has a navigation line. Of the practice texts only the closing one named a moved button; it now says **End practice** is at the bottom right (Enter). Screenshots of the start card, a folder, a column and the review were taken in English and German at 1,360 × 900 and 960 × 640 as a check, not committed: at 960 the column's sentence is shortened with "…" and shown in full on hover, the buttons keep their labels, and nothing overlaps.
### Open questions, with proposed answers

1. **Placeholder list.** Proposed: a fixed, short list of notations (`-`, `--`, `?`, `n/a`, `N/A`, `NULL`, `null`, `NaN`, `k.A.`, `k. A.`, `none`) as format knowledge like decimal commas, plus a structural case: a value without letters or digits that is frequent in an otherwise typed column.
2. **Small files.** Rare shapes are only reported when the common shapes cover at least 95 % of rows, so a 30-row file does not get a suggestion for every odd value.
3. **Strength.** Each rule's strength is the share of rows it affects, capped at 1; rules with a share under their threshold are not shown at all. Proposed cap on display: 6.
4. **Profile cost.** Computed once per column and cached for the open file; recomputed only after reloading the file.
5. **"Looks fine" from profiles.** Proposed yes (see GUI), so the to-check list is driven by the same generic rules the analyst sees.

### Test data (separate plan, after this)

Research (report `Messy CSV test datasets`, kept outside the repository) found: messy data with ground truth is reachable on raw.githubusercontent.com (Pollock CSV corpus MIT, Raha/Baran dirty/clean pairs Apache-2.0, Northwind rebuilt from Microsoft's MIT script, Library Carpentry DOAJ sample CC BY 4.0, ftfy mojibake cases Apache-2.0); German quirks are not, so a seeded generator makes decimal commas, German dates, placeholders, umlaut variants and windows-1252 damage. Fixtures go to `tests/fixtures/<purpose>/<case>/` with input, expected output, cell-level truth and metadata.

## 19. Plan: one place for moving through the steps

Status: built (all four phases, see the notes below and section 14).

### Why

Controls that move through the workflow sit in a different place on every screen, so the analyst looks for "how do I go on" each time:

| Screen | Back / leave | Finish the step and go on |
|---|---|---|
| Start card | — | **Open**, inside the card |
| Folder (step 1) | **Close**, **Other folder…** top right | **Open file**, middle of the page |
| Column (step 2) | **Close** / **Back to folder**, **Other file…** top right; the breadcrumb is a link | **Continue to 3** / **Leave as is** bottom right; **Accept file** in the middle once all columns are done |
| Values (step 3) | **Back to columns** top right | **Column done** top right, in the row of the file name |

### The rule: one place per kind of control

- **Step bar** (new; bottom edge of every screen, full window width, under the rail): moving one step. On the left **‹ back** one step. On the right the action that finishes this step and leads on, filled when it is the recommended way on, with the key on the button; at most one secondary button beside it. Between them one sentence: what the right-hand button will do, or why it is not available yet.
- **Layer rail** (left, unchanged): the map. Where the analyst is, what each step holds, and a click on a step above to jump back to it.
- **Header** (top): what is open (file, how it was read, project, column, recipe) and settings for the whole file (**Create project…**). No navigation; the folder breadcrumb becomes plain text.
- **Page**: decisions about one item stay next to that item: suggestion answers, **Expect these shapes**, **Reopen** and **Review again** of a settled column, Accept / Ignore / Skip of a proposal, Undo and Manual rule.

Back is in the bar and in the rail on purpose. The bar is the sequence (back, on), the rail is the map (jump). Step 1 has no step above it in the rail, yet needs a way back to choosing another file or folder, and a back key needs one fixed target.

### What the bar offers

```
┌ rail ┐┌──────────────────────────── page ────────────────────────────┐
│ 1 ●  ││                                                               │
│ 2 ◉  ││                                                               │
│ 3 ○  ││                                                               │
└──────┘└───────────────────────────────────────────────────────────────┘
 ‹ Zurück zum Ordner   2 Änderungen gewählt · 1 von 7 Ansichten   So lassen K  [Weiter zu 3: Werte aufteilen › Enter]
```

| Screen and stage | ‹ Back | Sentence | Secondary | Primary (Enter) |
|---|---|---|---|---|
| Start card | — | what the path names | — | **Open ›**, enabled for a file or folder |
| Folder, no project | ‹ Other file or folder | the folder needs a project | — | **Create project here** |
| Folder, file selected | ‹ Other file or folder | state of the file | — | **Continue to 2: check columns ›** (an accepted file: **Look at it again ›**, not filled) |
| Folder, all accepted | ‹ Other file or folder | the summary's first line | — | — |
| Column, being read | ‹ Back to folder / ‹ Other file | Reading the column… | — | disabled |
| Column, changes chosen | as above | n changes chosen · n of m views seen | **Leave as is** (K) | **Continue to 3: split values ›** |
| Column, nothing to change | as above | nothing to change | **Split anyway…** | **Leave as is, next column ›** (also K) |
| Column, settled column selected | as above | kept / split with ‹recipe› | — | **Next column ›**, or the acceptance once all are done |
| Column, all columns done | as above | every column is checked | **Write split file…** | **Accept file ›** / in a folder **Accept, next file ›** |
| Column, file accepted | as above | written to ‹path› | — | in a folder **Next file ›** |
| Values (all tabs) | ‹ Back to columns | n open · n steps | — | **Column done, next column ›**; filled once nothing is open or the leftover column is named |
| Values, practice | — | the practice task | — | **End practice** (the strip's own button goes) |

"‹ Other file or folder" leads to the start card; it replaces **Other file…**, **Other folder…** and **Close**. Without a folder, step 2's back is "‹ Other file" to the start card.

### Keys

- **Enter** presses the bar's primary button, except while a text field has focus or a dialog is open, and in step 3 while a proposal is open: there Enter accepts the proposal as before, so **Column done** takes Enter only when nothing is open.
- **Alt+↑** presses the bar's back button (up the rail). Esc keeps clearing the view filter, ← → keep paging the views, K keeps keeping a column.

### Behaviour changes

- Enter on a column with nothing to change leaves it as it is and goes to the next column; before, Enter opened the review. **Split anyway…** is a click.
- Choosing another file or folder takes one more click (back to the start card), where typing, dropping and the dialogs are.
- **Accept file** moves from the middle of the page into the bar; **Write split file…** sits beside it.
- **Column done** moves from the header to the bar; its label says where it leads.

### Code

- `StepBar<A>` and `StepMove<A>` in `widgets.rs`. A `StepMove` is a label, a hover text, an optional key, whether it is recommended and enabled, and the screen's action `A`. `StepBar::new(note).back(..).secondary(..).primary(..).show(ui) -> Option<A>` draws `Panel::bottom("step_bar")` before the rail (so the bar runs under it across the whole window), and handles Enter, Alt+↑ and the moves' own keys itself, unless egui wants keyboard input. A move without `A` is not drawn.
- Each screen builds its bar in one function (`fn step_bar(&self) -> StepBar<Action>`), so what a step offers is readable in one place.
- `FileStage` (`file_checks.rs`): `Reading`, `Deciding { changes }`, `Settled`, `Finished`, `Accepted`, from `FileChecks::stage()`; the file screen turns it into the bar. Unit tests: a column with a change answer is `Deciding { changes: 1 }`, keeping every column makes the file `Finished`, accepting it `Accepted`, reopening a column goes back.
- Step 3: `ReviewSession`'s open proposals decide whether **Column done** is recommended and whether Enter belongs to it; `DecisionBar::shortcut` keeps Enter while a proposal is open.
- Removed: `FileScreen::file_buttons` and the breadcrumb link, the folder header's buttons, `ReviewScreen::leave_buttons`, the buttons of `FileScreen::acceptance` and of `ColumnPage::decision` (its sentence becomes the bar's note; the **Expect these shapes** box stays in the page), `FolderScreen::details`' open button, the start card's **Open**, and the screens' own Enter handling that the bar takes over.
- Texts in English and German: new `other_file_or_folder`, `go_to_columns`, `look_again_file`, `next_column`, `back_key`; `column_done` becomes "Column done, next column ›"; `other_file`, `other_folder` and `close_file` go where nothing else uses them (the problem cards keep their own "choose another file").

### Phases (each one shippable)

1. **Bar and step 3.** `StepBar`, the values screen with its tabs and the practice. Check: Enter accepts while a proposal is open and finishes the column only when none is.
2. **Step 2.** `FileStage` with tests, the column screen's bar, the header without navigation, acceptance in the bar.
3. **Step 1.** Folder screen and start card; Alt+↑ on every screen.
4. **Docs and check.** README (the GUI section names the bar once instead of each button), section 14, the practice texts that name buttons; screenshots in English and German at 1,360 × 900 and 960 × 640. At 960 the sentence is shortened with the full text on hover; the buttons keep their labels.

**Built in phase 1.** `StepBar` and `StepMove` sit in `widgets.rs`; the review screen builds its bar in `ReviewScreen::step_bar` and shows it before the rail, so the bar runs under the rail. Refined while building: Enter presses the primary move only while it is recommended (the filled button), which generalises "only when nothing is open" to every step, and the page can still claim Enter (`forward_key_used_by_page`, an open proposal while its summary would also fill **Column done** after the leftover column is named). A key is shown on a button only while it works. **Column done** says "next column" only when `FileChecks::has_next_column_besides` finds one; for the last column it reads "Column done ›" and leads back to the columns. The secondary move and disabled moves are left for phase 2, where they are first used. The bar's note is "n open suggestions · n steps" ("nothing left open"). The practice strip lost its own **End practice**; the bar holds it, filled once every lesson is learned. Checked in Xvfb at 1,360 × 900 and 960 × 640 in German and English: Alt+↑ goes back to the columns, Enter accepts while a proposal is open and finishes the column once none is. Driving the review by keyboard showed that **Ignore** failed on category proposals (section 14, field statuses); that is fixed separately.

**Built in phase 2.** `FileChecks::stage` gives `FileStage` (`Choosing` when no column is selected, then `Reading`, `Deciding { changes }`, `Settled`, `Finished`, `Accepted`), tested by walking a file through every stage and reopening a column. `FileScreen::step_bar` turns the stage into the bar; `ColumnPage::decision_note` is its sentence while deciding ("2 changes chosen · 1 of 7 views seen"), and `ColumnPage::follow_up` keeps the **Expect these shapes** box (or the hint that the changes wait in step 3) in the page. The header lost **Other file…** and **Close**; the breadcrumb is plain text. `StepMove::enabled` greys out a move and drops its key; the bar adds "›" to the primary label itself, so the texts no longer carry it. Deviations from the plan: **Write split file…** stays in the column list instead of beside **Accept file** (one place, not two); the `Choosing` stage, which the plan did not list, offers **Keep all as they are**, recommended once only columns that look fine are left; with changes chosen, the secondary **Leave as is** keeps K. Without a folder the back is "‹ Other file or folder", as in step 1, since the start card takes both. Checked in Xvfb at 1,360 × 900 (German) and 960 × 640 (English, in a folder): K keeps the column, Enter keeps all that look fine, accepts the file and opens the next one, and Alt+↑ leads back to the folder.

**Built in phase 3.** `FolderScreen::stage` gives `FolderStage` (`NeedsProject`, `Empty`, `Choosing`, `Selected(file)`, `AllAccepted`), tested on a temporary folder from no project to every file accepted; `FolderScreen::step_bar` turns it into the bar. The folder header lost **Close** and **Other folder…**, the page lost **Create project in this folder** and the file's open button, and the folder's own Enter handling went. The open button reads **Continue to 2: check columns** for every file still to check (it said Open, Continue or Check again before) and **Look at it again** for an accepted one, not filled. The start card's **Open** moved into the bar, with the line that says what the path names as the bar's sentence; Enter in the path field still opens, since the bar leaves keys alone while a text field has focus. Added while building: going back to the start card keeps the path of the folder or file that was open (`StartScreen::at`), so a file next to it is a small edit away, and Enter opens the same again. Alt+↑ now works on every screen that has a step above it; the start card has none. Checked in Xvfb at 1,360 × 900 in German (typed folder → Enter → Enter creates the project → Enter opens the first file → Alt+↑ twice back to the start card) and at 960 × 640 in English.

### Open questions, with proposed answers

1. **The start card in the same bar?** Yes: it is step 1 without a choice yet, and **Open** in the bar is where every later "go on" is.
2. **A key for Split anyway?** No: Enter and K cover the two common ways, and splitting a column without changes is the exception.
3. **Dropping a file onto any screen opens it?** Not in this plan; today only the start card takes drops, and that stays.

## 20. Plan: reading and preparing the file (layer 1)

Status: phases 1 to 5 built, released with 0.6.0 (see "Built in phase 1" to "Built in phase 5" below).

### The idea

Today step 1 only chooses a file. How the file is read (encoding, delimiter, which row is the header, which rows and columns are left out) is decided silently and shown as one line in the header; when it goes wrong, the analyst gets an error card or, worse, columns that are subtly wrong two steps later. Layer 1 makes the reading visible and adjustable, and it is where the cells are prepared for everything that follows: the whole file as splitter reads it, live, next to what looks off, with a way to fix each finding and a list of preparation rules.

The data flow, and the layer that owns each part:

| Part | Works on | Layer |
|---|---|---|
| Reading | the bytes: encoding, delimiter, quotes, header row, rows and columns left out | 1 |
| Preparing | the cells, in place: an ordered list of rules, each for all columns or for some | 1 |
| Judging | the prepared columns: keep or split | 2 |
| Splitting | a prepared cell: new columns, each value normalised on its own | 3 |
| Output | the prepared file with the new columns | accepting |

### Principles

- **The source file is never changed.** The reading and the preparation are recorded and applied when the file is read; the output file carries the result.
- **The preview is the processing.** The preview, layers 2 and 3, `splitter apply` and `splitter check` read and prepare the file through the same core function, so what the analyst confirms is what is written.
- **Nothing that removes or changes data is applied unasked.** Encoding and delimiter start with the detected values, labelled "detected" (a fixed default would show most German Excel exports as garbage). A header row other than the first, and every preparation rule, is offered as a finding or written by the analyst, and changes data only once it is added. Leaving out empty rows and empty columns without a name is on by default, shown in the settings, since no value is lost.
- **Preparing changes cells, splitting makes columns.** One kind of operation does both (`NormalizeOp`, section 5): before splitting it changes the cell for everything that follows, the output included; after splitting it changes one new column's value. A rule that only some columns need is scoped to those columns, not applied to all.
- **Create anywhere, store in one place.** A preparation rule is written in layer 1, or from layer 3 with "Prepare this column…"; both end up in the one ordered list of the reading.
- **Advice where splitter cannot repair safely.** A quote that never closes, rows with a different delimiter, a second table further down: the finding says what is wrong, on which line, and how to fix it at the source ("open the file in a text editor, not in Excel").
- **Confirmed once, then quiet.** A reading confirmed for a folder applies to its next files; layer 1 stops again only when a file does not fit it.

### Screen

```
┌ rail ┐┌ reading ─────────────────┐┌ the file as read · 48 210 rows       [As read | Original] ┐
│ 1 ◉  ││ Encoding  windows-1252 ▾ ││    1  Artikelexport Dezember                       left out ▕│
│ 2 ○  ││           (detected)     ││    2  Stand: 17.12.2026                            left out ▕│
│ 3 ○  ││ Delimiter ;   (detected) ││  ▶ 4  Artikelnummer │ Bezeichnung     │ Hersteller │ Preis   ▕│
└──────┘│ Quotes mark fields  ☑    ││    5  A-1000        │ Monitor 27"▒    │ ▒          │ 199,00  █│
        │ Header row  4  ◂ ▸       ││    6  A-1001        │ Kabel▒2 m       │ Lenovo     │ 9,90    ▕│
        │ Leave out empty rows  ☑  ││    7  A-1002        │ Maus kabellos   │ Logitech   │ 19,90   █│
        │ Leave out empty columns  ││  Change 3 of 718  ‹ ›   ☐ Only rows with changes            │
        │   without a name      ☑  ││  Row 5 · Bezeichnung    Monitor 27"®  →  Monitor 27"        │
        ├ preparation ─────────────┤├ what looks off ─────────────────────────────────────────────┤
        │ 1 Non-breaking spaces    ││  ⚠ Rows 1–3 look like a title above the table  [Header row 4] │
        │   all columns · 412      ││  ⚠ 412 cells hold non-breaking spaces            [Add] [Show] │
        │ 2 "®" → nothing          ││  ⓘ Line 5120: a quote opens and never closes      advice ▸    │
        │   all columns · 96       ││                                                               │
        │ 3 "n/a" → nothing, whole ││                                                               │
        │   Hersteller · 210       ││                                                               │
        │ [+ Rule]  [Characters…]  ││                                                               │
        └──────────────────────────┘└───────────────────────────────────────────────────────────────┘
 ‹ Back to folder   windows-1252 · ";" · header row 4 · 3 rules      [Read like this, continue to 2 › Enter]
```

- **Reading** (top left): encoding, delimiter, whether quotes mark fields, header row (also by clicking a row in the preview), the two leave-out switches.
- **Preparation** (bottom left): the rules in the order they run, each with its scope and the number of cells it changes. A rule is switched off, edited, moved or removed here; switching it off is its undo. **+ Rule** opens the rule editor, **Characters…** the character list.
- **Preview** (centre): the whole file, drawn only where visible, so 300,000 rows scroll like 200. The header row is marked, rows and columns left out greyed, invisible characters shown as in layer 2 (`·` for a non-breaking space), changed cells tinted (▒).
  - The scroll bar marks the rows with changes (█), so their spread is seen before a single cell is read.
  - **Change n of m** with ‹ › (F3, Shift+F3) jumps from change to change and selects the cell.
  - **Only rows with changes** filters the same grid; all columns and the header stay.
  - The detail strip shows the selected cell before → after, invisible characters made visible.
  - **As read | Original** (with a shortcut) shows the cells without the preparation; it stays while scrolling.
- **What looks off** (below): the findings over the whole file, computed in the background like the column checks of layer 2. Each has its count, **Show** (the preview jumps to those rows, as a filter), and either the setting or rule that fixes it, or the advice.
- **Step bar**: back to the folder or the start card; the sentence sums up the reading; **Read like this, continue to 2** (Enter) confirms it.

#### The rule editor

```
┌ rule ───────────────────────────────────────────────────────────────────────┐
│ Replace   [ ®              ]  with  [                ]  ☐ Regex  ☐ Only whole cells │
│ Columns   ◉ All columns   ○ Only these columns                              │
│ Changes   Bezeichnung 94 · Artikelnummer 2 ✕ · Hersteller 0                 │
│                                                  [Cancel]   [Add rule]      │
└─────────────────────────────────────────────────────────────────────────────┘
```

- While the rule is written, the preview already marks what it would change and the counts per column follow every keystroke; the rule changes nothing until **Add rule**.
- **Replace** takes text, or a pattern with **Regex** on (for power users, like the raw regex in layer 3's Refine section). **with** is text, with `$1`-style group references when Regex is on; empty means remove.
- **Only whole cells** replaces a cell only when all of it matches: placeholders such as `n/a`, `k.A.` or `-` become empty without touching the same text inside longer values.
- **Columns**: *All columns* applies to every column, also to columns of later files; ✕ next to a column's count excepts that column. *Only these columns* names the columns, preset with those the rule changes; this is how a rule meant for some columns is kept off the others. When a rule for all columns changes only one column, the editor says so and preselects *Only these columns*.
- The same editor opens from layer 3 with **Prepare this column…**, scoped to that column.

#### The character list

```
┌ characters in this file ─────────────────────────────────────┐
│ „   U+201E   1 204   Bezeichnung                  [Replace…] │
│ “   U+201C   1 198   Bezeichnung                  [Replace…] │
│ ®   U+00AE      96   Bezeichnung, Artikelnummer   [Replace…] │
│ ·   U+00A0     412   4 columns                    [Replace…] │
│ ▸ Letters (ä ö ü ß é …)                                      │
└──────────────────────────────────────────────────────────────┘
```

- Lists every character outside plain letters, digits and ASCII punctuation, with its code point, how often it occurs and in which columns. Letters of other alphabets and with accents are folded under **Letters**, so umlauts do not clutter the list.
- **Replace…** opens the rule editor with the character filled in. Invisible characters can be chosen here, where they could not be typed.
- Mis-decoded text (`Ã¤`) shows up here and points to the encoding.

### Findings

| Finding | Fix in splitter | Otherwise |
|---|---|---|
| Text converted twice (`Ã¤`) | encoding *utf-8-twice* | — |
| Umlauts unreadable | another encoding | — |
| Rows above the header (title, date, empty rows) | header row n | — |
| Several columns with values but without a name; a name twice | header row, or rename in the source | advice |
| Empty rows, empty columns without a name | leave out (on by default) | — |
| Non-breaking spaces | ready-made rule: they become spaces | — |
| Invisible characters (zero-width space, soft hyphen) | ready-made rule: removed | — |
| Control characters | ready-made rule: removed | — |
| Spaces at the ends of cells, runs of spaces | ready-made rule: trimmed, collapsed | — |
| Rows with more fields than the header | quotes on or off, another delimiter | advice with lines |
| A quote that never closes | quotes off, when quotes are not used for fields | advice with the line |
| A second table further down (an empty row, then a row like a header) | — | advice with the line |

### Domain (core)

Reading:

- `ReadingSettings`: encoding, delimiter, `quotes_mark_fields`, `header_row`, `leave_out_empty_rows`, `leave_out_unnamed_empty_columns`.
- `ReadingSettings::detected(bytes)`: encoding and delimiter as today (`TextEncoding::detect`, `CsvDialect::detect_delimiter`), header row 1.
- `CsvSource::read(bytes, &Reading)` replaces today's detection inside `from_bytes`; `HeaderRow` takes the header row from the settings. The title-row search built for a17c40e becomes the finding "rows above the header", which proposes the row; it no longer changes the header row by itself.

Preparing:

- `NormalizeOp` (section 5) is the one kind of operation. It gains the ready-made rules `non_breaking_spaces`, `invisible_characters`, `control_characters` and `collapse_spaces` (`trim` already covers spaces at the ends), and `replace` and `regex_replace` gain `whole_cell` (default false). The new fields and variants are optional in TOML, so existing recipes stay byte-identical.
- `PreparationRule`: a `NormalizeOp` and a `ColumnScope`.
- `ColumnScope`: `AllColumns { except }` or `Columns(names)`. `applies_to(column)`.
- `Preparation`: the ordered rules. `prepare(column, cell)` runs the rules whose scope covers the column, in order, and is the one function the preview, the layers and `apply` call.
- `Reading`: `ReadingSettings` and `Preparation`, what layer 1 confirms. Serialised in `checks.toml` and in a recipe's `[input]`.
- `ChangeIndex`: for each rule, which cells it changes (row, column) and the counts per column; positions only, never a second copy of the values. Built in the background; the preview's marks, jumps, filter and counts read it.
- `CharacterInventory`: the characters of the list above with their counts per column.

Around it:

- `ReadingPreview`: the rows for the preview and the header's state (names, or the problem with them), built even when the header is not usable, so that layer 1 can show a broken file instead of an error card. A change of the reading settings parses again in the background, the visible rows first; a counter keeps an older run from replacing a newer one. A change of the preparation needs no new parse: visible cells are prepared while drawing, the `ChangeIndex` is rebuilt in the background.
- `ReadingFinding`: kind, count, example rows, and `Remedy` (a settings change or a ready-made rule) or advice. Computed over the whole file in the background.
- `ColumnFingerprint`: a hash of a column's values as read and prepared. It decides which decisions a later change of the reading touches (see below).
- Checklist: `[folders."<folder>".reading]` holds the confirmed reading of a folder, `[files."<file>".reading]` the exceptions. Logged as `reading_confirmed` with the settings, the rules and their counts.

### Preparation and the other layers

- Layer 2 profiles the prepared columns. Its "extra whitespace" suggestion adds a `collapse_spaces` rule scoped to the column instead of setting `clean_spaces` on a recipe.
- Layer 3 splits the prepared cell: section 5's "original cell" is the cell as read and prepared. **Prepare this column…** opens the rule editor scoped to the column; after adding, the review sample is read again, decisions stay and the statistics are measured again.
- A recipe records the preparation rules that covered its column when it was saved (`[input] prepared_with`, for information; it is not run from there). When the recipe is used where the reading lacks one of them, splitter names the missing rules and offers to add them, scoped to the column.
- `clean_spaces` stays readable in recipes and gives the same output as before (it changes what the steps see, not the source column); new cases use the preparation list, which also cleans the source column in the output.
- A later file of the folder with characters the folder's files did not have shows a note in layer 2's file header ("2 characters not seen in this folder before · Look at reading"); it does not stop in layer 1.

### When layer 1 stops

| Situation | Layer 1 |
|---|---|
| A file with no confirmed reading (no project, or the first file of a folder) | shown; Enter confirms |
| A file in a folder with a confirmed reading, no new finding, the columns as in the accepted files | passed; the rail shows step 1 as done with the reading |
| A file that does not fit the folder's reading (new findings, other columns, a header problem, a rule naming a column the file lacks) | shown, with what differs |
| The analyst clicks step 1 in the rail | shown |

### Changing the reading after column decisions

A changed setting or rule can change column names and values. On confirming, splitter compares each column's `ColumnFingerprint` before and after: columns whose values are unchanged keep their decisions; changed columns are sent back to **To check** marked *look again* (as with expected shapes today); columns that no longer exist lose their decisions. A dialog names them before anything changes. Recipes stay; the dry run on accepting checks them as today.

### Output

The output is the file as read and prepared: header row and data rows, without the rows and columns left out, every cell prepared (the source columns of split columns included), the new columns inserted as today, in UTF-8 (byte order mark as today). Today a file whose columns are all kept is accepted without writing anything; with layer 1, accepting writes the output whenever the reading changed something (a rule, rows or columns left out, another encoding than UTF-8), so a cleaned file for the next tool needs no extra button. The report lists the reading and each rule with its counts per column.

### CLI

- `splitter inspect` prints the reading, the findings with their remedies, and the character list.
- `inspect`, `profile`, `review` and `apply` take `--header-row N`, `--no-quotes` and `--prepare <ready-made rule>` for a single run; text and pattern rules are written in `checks.toml` or a recipe. In a project they use the confirmed reading of the file or its folder.
- When row 1 cannot be the header, the error proposes the row: `help: rows 1–3 look like a title; use --header-row 4`.
- `splitter check` reports files that do not fit their folder's reading.

### Phases (each one shippable)

1. **Explicit reading in the core.** `ReadingSettings`, `CsvSource::read`, header row, quotes switch, leave-out switches; stored per folder and file in `checks.toml`; CLI flags; the title-row search becomes a proposal (behaviour change: no silent skip). Tests on Excel-like exports.
2. **Preparation and findings in the core.** The `NormalizeOp` additions, `PreparationRule`, `ColumnScope`, `Preparation` in the one reading path, `ChangeIndex`, `CharacterInventory`, `ReadingFinding`, `ColumnFingerprint` and the rule for later changes, output of prepared files, report and log, `--prepare`. Tests per finding and per scope, and that recipes without the new fields stay byte-identical.
3. **The layer-1 page.** `ReadingScreen` with the reading settings, the preparation list, the whole-file preview with its marks, jumps, filter, detail strip and original view, the rule editor, the character list and the findings; the folder screen leads to it; the stop rules; the dialog for changes after decisions; English and German texts.
4. **Preparation in the other layers.** **Prepare this column…** in layer 3, layer 2's whitespace suggestion as a rule, `prepared_with` in recipes and the offer to add missing rules, the note on new characters.
5. **Docs and check.** README, section 14, the practice (no layer-1 lesson unless asked), screenshots in English and German at 1,360 × 900 and 960 × 640, a 200,000-row file for the background work.

**Built in phase 1.**

- `ReadingSettings` (`reading.rs`) replaces `DialectOverrides`: encoding and delimiter are `None` while left to detection, the header row is a `RowNumber` counted from 1, the delimiter a `Delimiter` (one ASCII character, `\t` for tab). `CsvSource::open` and `from_bytes` take it; the plan's name `read` was not needed. Only values that differ from the default are written.
- A title above the table stops reading with `title_above_header` and `Fix::ReadFromHeaderRow(row)`; read with that header row, the rows above are left out and counted. `leave_out_unnamed_empty_columns = false` keeps such columns as unnamed columns, so more than one gives `unnamed_columns`. Empty rows are left out and counted (`empty_rows_left_out`), also from the output.
- `checks.toml` holds `[folders."<folder>".reading]` (the project root is `"."`) and `[files."<file>".reading]`; a file keeps its own reading only where it differs from its folder's, and a new reading reopens an accepted file. `Workspace::reading_of` gives a file's reading, `remember_reading` keeps it and logs `reading_confirmed` (log schema 5).
- Until the layer-1 page existed, the window set a file's reading from the problem card: **Read from row N** and **Read repaired** (on the start card, the folder and the file) open the file that way and keep the reading for the file. Phase 3's page confirms a folder's reading.
- The CLI takes `--header-row N` and `--no-quotes` next to `--delimiter` and `--encoding`; every command reads a file as its project keeps it, the flags win for the run.
- Moved to phase 2: the reading in a recipe's `[input]` for `apply --recipe` outside a project. A recipe stores the encoding that was detected, and forcing it on other files would garble them without the findings that notice it.

**Built in phase 2.**

- `Reading` is `ReadingSettings` with its `prepare` list of `PreparationRule`s (`preparation.rs`); no second type was needed. A rule is written like a recipe's `normalize` operation with `columns = [...]` or `except = [...]` next to it; both at once, an empty `columns`, a map without its `table` (map files are read only by recipes), a map that stops on unknown values and keys an operation does not take are rejected when `checks.toml` is read. `NormalizeOp` rejects misspelt keys now in recipes too.
- `Preparation::for_columns` compiles the rules for a file's columns once; `CsvSource::source_records` prepares every record, so profiles, reviews, the dry run and `apply` read the prepared cells, and `records_as_read` gives the cells before it. `HiddenCharacter` names the characters the ready-made rules repair and is shared with layer 2's writing checks. `collapse_spaces` is `clean_spaces` as a rule: runs of white space, line breaks included, become one space and the ends are trimmed.
- `CsvSource::changes` builds the `ChangeIndex` in one pass; `ReadingFinding::all_in` finds the table's findings over the prepared cells (the "second table" became `repeated_header`: a row equal to the header; a rule naming a column the file lacks is a finding too). `Remedy::applied_to` turns a finding's remedy into the changed reading. `CharacterInventory` counts the cells as read, so a character stays listed after a rule replaces it.
- `ColumnFingerprints` hash each column's prepared values; `ReadingChange::between` names the changed and gone columns. `Workspace::remember_reading` forgets their verdicts (every verdict when the earlier reading no longer reads the file) and returns the change; the window names the columns in its status line until phase 3's dialog asks first.
- Output: `CsvSource::changes_content` tells when a file with only kept columns still needs output; accepting in the window writes it, `splitter apply <file> --out <file>` writes it without a recipe. The report's rows are counted by the run itself.
- CLI: `--prepare <ready-made rule>` (repeatable, `-` or `_`) adds a rule for all columns for one run; `inspect` prints the rules with their counts, the findings with remedy or advice, and the character list. The extra-fields line of `inspect` became the finding.
- Moved to phase 4, with `prepared_with`: the reading in a recipe's `[input]`.

**Built in phase 3.**

- `reading_screen.rs` holds `ReadingScreen`: the settings and the rule list on the left, the preview in the centre, what looks off below, the step bar. The rules carry an on/off switch; only rules that are on go into the reading, and confirming drops the others. Any change reads the file again on a thread of its own (`BackgroundReading`): the rows first, then `FileFindings` (the `ChangeIndex`, the findings and the character list); a new run replaces the receiver, so an older one cannot deliver. A change of the rules parses again too, which the plan wanted to avoid; on the files at hand it is quick, and phase 5 measures it on 200,000 rows.
- `ReadingPreview` (core) indexes where each row of the file starts, so the grid parses only the rows on screen, and knows each row's role (above the header, header, left out, data, unread when the header does not read). `file_preview.rs` draws it: the column names over the grid scroll sideways with it, a click on a row number makes it the header row, changed cells are tinted, the cells the rule being written would change are tinted in the warning colour, hidden characters show as `·`. `ChangedCells` holds the stops for **Change n of m** (F3, Shift+F3), the rows for **Only rows with changes** and the marks beside the scroll bar; **Show** on a finding filters the same grid by the finding's data rows; F4 switches to the original.
- `rule_editor.rs` holds `RuleEditor` and `CharacterList`. The editor counts the cells per column on its own thread (`CsvSource::cells_changed_by`), for all columns, so excepting a column (×) needs no new count; ready-made rules open with only their columns to change. **Only this column** answers the hint when a rule for all columns changes one column; the plan preselected *Only these columns*, a button is less surprising. The editor is a window that can be moved off what it covers.
- Stop rules: `Workspace::reading_doubt` gives `ReadingDoubt::{NotConfirmed, DoesNotFit, OtherColumns}`, or `None` when the file passes. `ReadingScreen::open` is how the start card, the folder and **Next file** open a file; a launch that names a column or a recipe still goes straight to it. Difference from the plan: only findings that break the reading stop a file (`FindingKind::needs_a_look`: text converted twice, unreadable characters, a quote that never closes, extra fields, a repeated header, a rule for a missing column); hidden characters, extra spaces and kept empty rows do not, since rules tidy them and layer 2 shows them. "New findings" would need the findings of the folder's accepted files, which are not kept.
- `Workspace::confirm_reading` keeps the first confirmed reading of a folder for the folder and pins the default reading on files of the folder that were worked on before; a later file with a different reading keeps its own. Outside a project the readings confirmed in the window are kept for the session (`SessionReadings`). With decided columns the dialog **Columns to check again** names what the new reading changes (`Workspace::reading_change`, a dry run) before anything is kept; outside a project every decided column counts as changed, since nothing kept their values.
- The rail's step 1 opens the page again for the open file; back leads to the columns as they were, and so does confirming an unchanged reading.
- Added while building: the finding "more fields than the header" offers **Read the column names from row N** when the first row reads as a header but a fuller row further down looks like one (a title without delimiters, which phase 1's proposal did not catch). The interface font has no arrows, so the monospace font is its last fallback.
- Checked in Xvfb at 1,360 × 900 in English and German (ready-made rules from the findings, a whole-cell `n/a` rule with the live count and *Only this column*, F3, step 1 from the rail and back; a folder whose first file reads from row 3, the second passing straight to its columns, the third stopping at its header; the dialog after a rule on an accepted file) and at 960 × 640 in German with the character list.

**Built in phase 4.**

- Recipes: `InputSettings::remember_reading` (in `Workspace::start_review`) writes `[input.reading]`, the reading's settings without its rules where they differ from the default, and `prepared_with`, the operations of the rules that covered the column (an inline list, for information). `InputSettings::missing_preparation` names those the current reading leaves out for the column; the apply report then carries `Warning::MissingPreparation`, which counts as a reason to look again, so a take-over sends the column back with it and `splitter apply` and `check` print it. `Workspace::reading_for_recipes`: in a project the project's reading, outside one the reading the first recipe remembers; `apply --recipe` reads that way and its flags still win. Recipes without the new fields are written as before.
- Layer 2: the extra-spaces suggestion is answered by **Clean up with a rule** (`Suggestion::preparation_rule`, `collapse_spaces` for the column) instead of a Change toggle, and no longer makes a prepared step; `PreparedChange::CleanSpaces` went. Under the suggestions, a chosen recipe whose `prepared_with` the reading lacks shows the rules with **Add for this column**.
- `FileChecks::prepare_further` reads the file again with the added rules and keeps the reading with `Workspace::confirm_reading` (outside a project for the session). Only the columns whose values changed are profiled again; the others keep their profile and verdict. A changed split column stays with its recipe, in progress; a changed kept column is marked to look again, as the plan's rule for changes after decisions says. A rule added for a later file of a folder is kept for that file, since the folder already has a confirmed reading; the next file notices it through the recipe.
- Layer 3: **Prepare this column…** opens the rule editor for the reviewed column (`RuleEditor::for_column`, `ColumnPreparation`), with live counts from a `ReadingPreview` read when it opens. Adding reads the file again and restarts the review with the recipe as it stands: the accepted steps and the declined-for-good stay; what was only skipped, and the undo history, start anew. The file's next layer-2 view uses the new reading.
- New characters: `AcceptedFile::of` records the file's unusual characters (`characters`), and `Workspace::new_characters` names those of a file that no accepted file of its folder had (none while no accepted file of the folder recorded them). The window looks for them on a thread when a file opens in a project and shows "n characters not seen in this folder before · Look at reading" in layer 2's header, the characters on hover; the link opens step 1.
- The CLI's `profile` proposes the preparation rule for extra spaces.
- Checked in Xvfb at 1,360 × 900, in English and German: the rule from layer 2 (the column then looked fine), a replace rule from layer 3 with its live count and the review restarted on the prepared values with its accepted step, the recipe's `prepared_with`, and in the folder's next file the take-over naming the missing rules, **Add for this column** keeping the column with its recipe, the new-character note and its link.

**Built in phase 5.**

- `splitter check` reads each new or changed file with its kept reading first: `FileCheck::Unreadable` carries the problem when the reading does not read the file (a title above the table), `FileCheck::ReadingDoesNotFit` the findings that break it (`FindingKind::needs_a_look`, as for the window's stop). A folder without a confirmed reading is not flagged, as the CLI never confirms one; before, the first unreadable file stopped the whole check.
- Performance on 200 000 rows: `#[ignore]` checks in `evaluation_and_performance.rs` for the rows of a reading with rules, the whole file's changes, findings and characters, the fingerprints, a rule's live count and adding a rule in a project; the timings are in section 14.
- The practice stays a review of layer 3 without a lesson on layer 1, and does not offer **Prepare this column…**.
- Checked in Xvfb at 1,360 × 900 and 960 × 640 in English and German: the reading page of a file with a title, non-breaking spaces and double spaces, its ready-made rules, the file screen's **Clean up with a rule**, the review and **Prepare this column…**. Fixed on the way: the findings panel kept the height of its first frame (one line while the title stopped the reading), so later findings were cut off; it now keeps its own height. German says *Schritt 3* like the rail, not *Ebene 3*.
- The preview's cells have one width, so long values end in … until a cell is chosen; left as it is.

### Decisions

Settled in discussion:

1. **Starting values:** detected for encoding and delimiter, labelled as such; everything that removes rows or changes values only once added.
2. **Stops:** only for files without a confirmed reading and for files that do not fit their folder's reading.
3. **One kind of operation:** layer 1's rules and layer 3's normalisation are the same `NormalizeOp`, at two places in the data flow: preparing changes the cell for everything that follows, normalising changes one new column's value. The technical repairs are ready-made rules of the same kind.
4. **Text and patterns:** a rule replaces text, or a pattern for power users, with text (`$1` allowed) or nothing; *only whole cells* for placeholders. The character list suggests only unusual characters; anything can be typed.
5. **Scope:** all columns (with exceptions) or only named columns. A rule for some columns is kept in the reading's list, not in a recipe: kept columns have no recipe, and a recipe leaves its source column unchanged in the output, while preparing must change the column itself. Recipes record the rules they were built on instead.
6. **Where the reading is kept:** per folder in the project's `checks.toml`, with exceptions per file; outside a project for the session, and in a recipe's `[input]` when a recipe is saved, so `apply --recipe` outside a project reads the same way.
7. **Changes after decisions:** allowed, with the fingerprint rule and a dialog that names the touched decisions.
8. **Reviewing changes:** the whole file in the preview, changes as marks over it (tint, scroll bar, jumps), "only rows with changes" as a filter of the same grid, before → after in the detail strip, the original as a toggle. No forced step through every change.
9. **New characters in a later file:** a note in layer 2, no stop.
10. **The automatic title-row skip from a17c40e:** stays until phase 1, which turns it into a proposal.

## 21. Plan: the findings of the test pass

Status: rounds A to D built, released with 0.6.0. The findings, with their IDs, are in [TEST_REPORT.md](TEST_REPORT.md); this section records what the team decided to do about them, in four rounds, each one shippable.

### Principles confirmed

- **Rules stay independent of each other.** A step finds its field by content over the whole cell, never by what earlier steps took; overlaps are shown, not prevented. (Section 23 refines this: a step may name one extracted column to read, and depends on nothing else.)
- **No guessing.** Where the right repair is unknown (which split fields belong together, which line has which encoding), splitter names the problem and offers an honest option, such as leaving rows out and listing them, instead of a repair.
- **The review promises what `apply` does.** On the file a recipe was built on, the review's statistics and preview equal `apply`'s output.

### Round A: correctness

1. **Delimiter (T-01, T-02).** A candidate is scored by the share of rows that agree with its most frequent field count and by the share of lines that contain it; a delimiter that does not occur in the file is never chosen. When no candidate convinces, the preferred delimiter is *assumed* ("angenommen"), not "erkannt", and a one-column reading in which another candidate occurs on most lines is a finding that needs a look ("the file probably uses `,`") with the delimiter as its remedy.
2. **One meaning of coverage (T-04).** Coverage is the share of rows that get a valid value; ambiguous and out-of-range rows are not covered, in the proposal's statistics, the stored `stats.coverage` and `apply`. The preview shows what `apply` writes: empty and *ambiguous* where several values were found, not the first one.
3. **The residual keeps what was not written (T-06).** Text of ambiguous and out-of-range matches stays in the residual.
4. **Overlaps at accept time (T-05).** The review names the accepted steps a proposal takes the same text as, with the number of rows, before it is accepted.
5. **The input is never the output (T-07).** `apply` refuses an output path that is the input file.
6. **Only text is read (T-10).** A file starting like a ZIP archive (an `.xlsx`), an OLE2 file (an old `.xls`) or with many control characters stops with a problem that says what it is.
7. **A safe remedy for double conversion (T-12).** UTF-8 converted twice through Latin-1 is recognised as well, and control characters that are part of such text are not offered for removal.

**Built in round A.**

- `DelimiterFit` measures a candidate over the first 100 records from the header row on: the most frequent number of fields among the records it splits, the share agreeing with it, the share it splits at all, and whether it splits the header row. A candidate counts only when it splits the header row and more than half of the records; the best scores by agreement plus share, then by fields, then by preference. It is *detected* from 80 % agreement, otherwise *assumed*; with no candidate the preferred delimiter is assumed. Requiring the header row keeps a column of decimal commas (`Preis` / `12,99`) whole, at the price of reading a table with a title above it with the preferred delimiter until its header row is set. `CsvSource::delimiter_origin` (`Chosen`, `Detected`, `Assumed`) gives the window its "angenommen" and `inspect` its `(assumed …)`. `FindingKind::OtherDelimiter` names a candidate that would split a one-column reading, with `Remedy::Delimiter`. Pollock: 2,285 of 2,288 delimiters right, 235 before.
- `MatchTable` keeps what `apply` writes for each row (`FieldOutcome`) next to the matches. `PatternStats::coverage` and `matched_rows` count the rows that get a value; `ambiguous_rows` counts rows whose matches give different values, over the whole cell. Which text is new to the recipe (`new_text_rows`) still decides which proposals are listed, so that the residual drives discovery while the numbers promise what `apply` does. The preview carries `FieldOutcome`s and shows the status where several values left a field empty.
- `StepExtraction::covered` is empty when the step writes no value, so ambiguous text stays in the residual and claims no text from other columns.
- `Workspace::apply` refuses an output that `CsvSource::is_read_from` (canonical paths): `SplitterError::OutputIsInput`, kind `output_is_input`.
- `NotText` looks at the first bytes: the ZIP and OLE2 starts are a `Workbook`, more than 5 % control bytes in the first 4 KiB (UTF-16 aside) is `Binary`; reading the header stops with kinds `workbook` and `not_text`.
- `TextEncoding::bytes_before_second_conversion` maps U+0080 to U+009F back to their bytes as Latin-1 does and every other character as windows-1252 does; `looks_converted_twice` and `utf-8-twice` use it. A cell that looks converted twice gets no control-character finding.

### Round B: defaults and responsiveness

1. **Output next to the input (T-08).** Outside a project the window writes the output and the recipe next to the input file; the input's fingerprint is added to the name only when the name is taken.
2. **A byte order mark for Excel (T-09).** The window and projects with the German locale write one by default; the CLI keeps its flag.
3. **Mixed encodings (T-11).** A file that is mostly valid UTF-8 but read as windows-1252 because of a few lines gets a finding naming those lines.
4. **Leaving rows out (T-13).** Rows with more fields than the header can be left out by a reading switch, offered as the finding's remedy; they are counted and their lines listed.
5. **Apply off the UI thread (T-25)** with a running indicator.
6. **Live counts (T-29)** wait until typing pauses and a newer count replaces an older one.

**Built in round B.**

- Outside a project, `Workspace::default_output` and `file_output` name the output after the recipe or the file, in the workspace's folder, which in the window is the input's folder (`OpenedCsv` makes a relative path absolute first). The short fingerprint is added only when a file of that name exists whose report (`PlanReport::input_of`) names another input. In a project the output folder keeps the fingerprint, as it holds outputs of many inputs.
- `Workspace::apply_options` writes a byte order mark when the locale's Excel needs one (`Locale::writes_byte_order_mark`: the semicolon languages, so German and the default); the window's box starts from it and is labelled "Für Excel: Byte Order Mark (BOM) schreiben". The CLI keeps `--bom`.
- `FindingKind::MixedEncodings`: in a file read as windows-1252, a cell whose text is UTF-8 bytes (it re-encodes to valid UTF-8) is named, with advice and no remedy, since neither encoding reads the whole file.
- `ReadingSettings::leave_out_rows_with_extra_fields` leaves out rows with more fields than the header, counts them and keeps the first of their lines (`CsvSource::rows_with_extra_fields_left_out`, in the reading report and in `inspect`); the extra-fields finding offers it as its remedy unless a header row further down explains the rows. CLI: `--leave-out-extra-fields`. Joining the fields stays deferred: which ones belong together cannot be told.
- The Apply page writes on a thread of its own (`RunningApply`, which reads the file again with the same reading) and shows a spinner meanwhile; the button waits for it.
- The rule editor's counts (`ColumnCounts`) start once typing has paused for 300 ms, and a newer count stops the older one through `CsvSource::cells_changed_while`.

### Round C: tests

1. A test that the review's statistics and preview equal `apply`'s on the file the recipe was built on, and that every character of a cell ends up in a column, the residual or an ignore.
2. Pollock: a committed subset with its parameters (MIT), scored in CI: delimiter, header row and column count, with the clean files as a control and a minimum rate.
3. A seeded generator of tables (delimiters, quoting, line ends, byte order marks, encodings, titles, ragged rows) whose readings must recover what was generated, line numbers included.
4. Smoke tests of the window's main paths, headless.
5. The texts in both languages checked for counted nouns.
6. The ignored performance checks run on a schedule, with their timings kept.

**Built in round C.**

- `review_session.rs`: the processor and notebook reviews (with ranges, missing values and ignores) are scripted on the whole demo file; each step's coverage as the review showed it, and every value and residual of the preview, equal what `apply` writes, and every character of a cell is in a column, the residual or a separator (`assert_apply_writes_what_the_review_showed`).
- `tests/data/pollock/`: 36 files of the Pollock benchmark (MIT, with `LICENSE` and `NOTICE.md`), kept byte for byte by `.gitattributes`. `benchmark.rs` reads them as a user would, taking the delimiter and header row splitter offers, one at a time (`support::read_as_offered`), and scores delimiter, header row and column count against Pollock's parameters: the clean files must read exactly, the polluted ones at least 85 % right (the subset holds the hard cases; the whole benchmark, scored with `SPLITTER_POLLOCK=<folder>`, reads 99.9 %, 99.9 % and 98.9 % right). Files without a header row or without data are left out, as splitter needs both.
- `support::generated::GeneratedTable`: 300 seeded tables with every candidate delimiter, quoting where needed and needlessly, LF and CR LF, UTF-8 with and without byte order mark, windows-1252 and UTF-16, a padded or bare title, rows with extra or missing fields, empty rows and values over several lines. Reading each must give the delimiter, encoding, header, rows above it, empty rows left out, and every record's fields, width and line.
- The generator found that a bare title (`Artikelliste` alone on the first line) hid the comma of the table below it: the file read as one column, merely *assumed*. `CsvSource::probable_other_delimiter` now also looks below the rows a candidate leaves whole when the first row it splits reads like column names (`DelimiterFit::measure_below_title`), unless the delimiter read with splits those rows too, since the header row further down is then what is needed. Detection itself is unchanged, so nothing is guessed silently: the finding offers the comma, and the reading with it offers the header row.
- The window's main paths run headless in `app.rs` (`Headless`): the start screen, a file to its reading and with Enter to its columns, a named column to its review, a folder to its files, a workbook to its reading.
- `language/mod.rs`: a test reads both languages' texts and fails when a template puts a bare count before a word that a counted noun has only in the plural ("1 Beträge"), except the end of a range. The texts it found count with `Counted`, whole phrases where the verb agrees ("1 Betrag ist null"; `Counted::fill` for phrases with further gaps). This also settles T-20.
- `.github/workflows/performance.yml` runs the ignored performance checks every Monday and on demand, with their timings in the run's summary and kept as an artifact for 90 days.

### Round D: polish

Identifier columns get no amount view (T-19); counted texts (T-20, T-26); plural endings ranked below other spelling variants (T-21); the length view's outliers by the interquartile range (T-22); a default column name in the CLI review (T-24); a project file that cannot be read is reported (T-27); a recipe's file and step in its errors (T-28); delimiters named in the window (T-30); the rule editor's first field focused (T-31).

**Built in round D.**

- T-19: `AmountSummary::of` leaves out identifier columns (`Identifiers`): at least 20 whole numbers, all different, nine in ten rising from row to row. Such a column has no distribution view and no amount suggestions; quantities, which repeat, keep theirs.
- T-21: `SpelledWord::differs_by_plural_ending` (`s`, `es`, `e`, `en`, `n`, after folding case and umlauts) keeps `bottle` and `bottles` out of one spelling group. Only the profile's spelling view leaves them apart; the typo matching of a review is unchanged.
- T-22: the length view already used the quartile fence (Q3 + 3 × IQR). Its noise came from columns where most values share one length, where the spread is zero and the fence sits at the median: every value a character longer counted. A value now counts as much longer only beyond the fence *and* beyond 1.5 × the median (`LengthTally::longest_usual`); laptops `Cpu` reports 0 instead of 120.
- T-24: in a scripted review (stdin not a terminal) an empty answer to the column name takes the suggested name, as the pre-filled line of an interactive review does on Enter. Without a suggestion, an empty name still cancels.
- T-26: counts in the step bar, the residual line, the folder's figures and a proposal's problem count use the language's number format.
- T-27: `Workspace::locate` returns `Result<Option<Workspace>>`: no `project.toml` is `None`, a `project.toml` that does not read is an error with its file and position, in the window as in the CLI. Before, both meant "no project", and the checks were silently not saved.
- T-28: `Recipe::from_toml` compiles every step's pattern and reports an invalid one as `InvalidStepPattern`: the step (`stp_cpu (CPU)`), the file and the line and column of the pattern, kind `invalid_regex`.
- T-30: the delimiter choices are named: "Semikolon ( ; )", "Komma ( , )", "Tabulator", "Senkrechter Strich ( | )", in the sentences that name a delimiter too. A custom delimiter stays out: the four candidates are what detection compares, and no test file needed another.
- T-31: the rule editor focuses "Replace" when it opens, or "with" when a character to replace is already filled in. The focus is requested once the click that opened the editor is over, since egui gives the focus up on a click outside the field.

### Deferred

A memory budget for profiles; `sep=` lines (T-14); files without a header row and unnamed columns (T-15, T-16); backslash escapes and comment lines (T-17); summary rows (T-18); column widths in the preview (T-32); joining split fields; decoding line by line.

## 22. Plan: the whole column in the review, and one rule editor

Status: rounds E1 and E2 built, released with 0.6.1. Two weak spots of layer 3, found after 0.6.0, in two rounds, each one shippable.

**The whole column is not visible in the review.** Layers 1 and 2 scroll through every row; layer 3 shows 20 rows of its 20 000-row sample, and its filters (*without a match*, *needing attention*, *corrected*) stop at 20 rows as well. The figures say how much a rule covers, but not how it treats the rows the analyst knows to be difficult, and rows outside the sample are never shown.

**A proposal and a manual rule are edited differently.** A proposal can be refined (range, several matches, nothing found, unless, regex, spellings, alternatives) but its type is fixed: a value proposal cannot become a yes/no column. A manual rule has a type, a name and a regex, shows only figures and not the preview, and has none of the refinements. An accepted rule can only be removed.

### Decisions

- **One rule, three ways in (UX).** A proposal is a rule filled in, a manual rule an empty one, an accepted rule a saved one; all three are edited in the same place with the same options. The type is a choice at the top: **Wert · Ja/Nein · Rauschen**, preset from the proposal; the accept button says what happens ("Als Ja/Nein-Spalte übernehmen", "Als Rauschen entfernen"), and the name field is hidden for noise. `I` stays the shortcut for noise.
- **The preview is the whole column (UX, data scientist).** The same scrolling table as layers 1 and 2, with the row numbers of the column. The filters become buttons with their counts over the whole column ("Alle 1.000.000 · Kein Treffer 12.345 · Prüfen 87 · Korrigiert 410"), and a list of the values the open rule writes, with their counts; a click on a value shows its rows. Scrolling a million rows is not reviewing them: the value list and the filters are where a rule is judged.
- **Sample for ranking, whole column for counting (data scientist).** Proposals are found, measured and ranked on the sample, which is precise enough for that (a share of 20 000 rows is within about ±0.7 points) and keeps the review fast. The counts on the filters and in the value list come from the whole column, since the rare rows are what the sample misses; the figures of a proposal say that they come from the sample.
- **What the review shows is what `apply` writes (engineer).** The whole-column view splits each row with the recipe compiled as `apply` compiles it, reads each cell with the recipe's input settings first, and extracts the open rule's value with the same compiled step.
- **Cheap where it matters (engineer).** The table splits only the rows on screen. The counts take one pass over the column on a thread of their own, restarted after each decision or edit and stopped when a newer one starts (as the rule editor's counts since round B). The session keeps the column it was started with, shared, not copied per view.
- **The figures follow the type (data scientist).** Coverage and distinct values for a value, the share of yes for a yes/no column, the shrinking residual for noise: switching the type measures again.
- **Switching the type loses nothing (engineer).** The value settings (range, several matches, nothing found) stay in the draft while it is a yes/no or noise rule and come back when it is a value again. A value rule without a capture group already takes the whole match, so every pattern works as every type. The recipe format does not change: a step already carries its type.

### Round E1: the whole column in the review

1. Core: `ColumnSample` keeps the whole column (shared) besides its sample; `ReviewSession::whole_column()` returns a `WholeColumn`: the column, the recipe's input settings, the compiled recipe and the open rule's compiled step. `WholeColumn::row(n)` is the row as the preview shows it; `WholeColumn::outcomes(still_wanted)` counts the rows of each filter and the rows of each value, and gives up when no longer wanted. `PreviewRow` is built by one function for the sample preview (CLI) and the whole column.
2. Window: the review's preview becomes a scrolling table over the whole column, with row numbers, the filters with their counts, and the value list beside it; counting runs on a thread and shows that it is running.
3. Tests: the whole column's rows equal what `apply` writes; the outcomes agree with a row-by-row count; a count that is no longer wanted stops.

**Built in round E1.**

- `ColumnSample` keeps the whole column as read (`Arc<[String]>`, shared with the session, not copied); `ReviewSession::whole_column()` gives a `WholeColumn` (`whole_column.rs`) with the recipe compiled as `WorkingSample` has it and the open rule's `CompiledStep`. `PreviewRow::of` builds a row for the sample preview of the CLI and for the whole column alike.
- `WholeColumn::outcomes` passes over the filled rows once: the rows of each filter (`RuleOutcomes::rows_of`, the filter definitions of `PreviewRows::selects`) and the rows of each value `apply` writes (a found value or the one written when nothing is found; ambiguous and out-of-range fields write none), most rows first. It looks every 4096 rows whether it is still wanted. `PreviewRows::Spread` is now `All`: every row of the whole column, or rows spread over the sample in a preview of a few.
- Window: `ColumnBrowser` (`column_browser.rs`) replaces the 20-row table: a table that scrolls by rows (only the rows on screen are split), the filters with their counts, **Werte der Regel** on the right; the count runs on a thread, is replaced after each decision or edit and stops when dropped. The filter stays across decisions; a chosen value does not, since the rule's values change.
- Counting the open rule over 100 000 rows takes about 45 ms (release build; the performance check allows 1 s); over 1 000 000 rows the counts arrive while the window is still settling.

### Round E2: one rule editor

1. Core: the open proposal becomes a rule draft with an origin (proposal, manual, accepted step) and `set_kind`; a manual rule is an empty draft edited with the same operations; editing an accepted step replaces it under its id, logged as `edit_step`. Accept writes the step of the draft's type, and `ignore` remains accepting as noise.
2. Window: the type choice and an accept button that names the type; **Eigene Regel** opens an empty draft in the review (the dialog goes); **Bearbeiten** on an accepted rule opens it; the figures follow the type.
3. CLI: a key in the review switches the type.
4. Tests: switching the type and back keeps the value settings; a manual draft refined and accepted equals the same rule written by hand; editing a step keeps its id and position, and undo restores it.

**Built in round E2.**

- `ProposalDraft` is now `RuleDraft` (`draft.rs`), with a `DraftOrigin`: a queued proposal, the person's own rule, or an accepted step. It keeps the step it was opened with (for *edited* and **Discard edits**) and the steps of the other types it was switched away from: `set_kind` takes the set-aside step of the new type, if any, gives it the current rule and measures again, so a range survives a detour through yes/no. The vocabulary is offered from the step the draft was opened with. A rule with neither pattern nor values is blank: it measures as nothing, is left out of the previews, and cannot be accepted. `display`, `proposer` and `suggested_name` answer for every origin, so the window and the CLI no longer reach into the proposal.
- `ReviewSession`: `start_manual_rule(kind)`, `edit_step(id)`, `close_rule()` and `set_kind(kind)`. While a step is edited, the sample is applied with the recipe without it (`Recipe::without_step`), so its figures and the whole column show it beside the other steps, as `apply` runs them (steps do not take text from each other); its own column name stays allowed. `accept` writes the draft's type, replaces an edited step under its id (`Recipe::replace_step`, same place in `order`, same origin) and logs `accept`, `ignore`, `manual` or `edit_step` by origin. `ignore` is `set_kind(Ignore)` plus `accept`, and `add_manual` is opening, editing and accepting an own rule, both as one decision. Declining and skipping refuse a rule that is not a proposal. The log snapshots the proposal only for proposal drafts (`QueuedProposal`).
- Window: the decision bar starts with **Art: Wert · ja/nein · Rauschen**; the accept button is **Annehmen**, **Als Ja/Nein-Spalte annehmen** or **Als Rauschen entfernen** (the existing verb kept rather than *übernehmen*), the name field is hidden for noise, and the decline buttons give way to **Schließen** (Esc) for own and edited rules. The figures follow the type (uniqueness, values and problems only for a value). **Eigene Regel** opens a blank own rule with its refinements open, the regex first and focused; `ManualRuleDialog` is gone. **Bearbeiten** sits next to **Aus dem Rezept entfernen** on a done step; the headline says **Eigene Regel** or **Regel ändern**, and own rules are shown as proposed by *Eigene Regel*.
- CLI: `t` chooses the type of the open rule; `a` on a noise rule removes it without asking for a name.

### Sorting the tables (added with 0.8.0)

- `RowOrder` (core, `row_order.rs`) sorts rows by the values of one column; `WholeColumn::sorted_by` and `ReadingPreview::sorted_by` give it theirs. It only orders the view: recipe, checklist and output never see it.
- `TableSort` (GUI, `table_sort.rs`) is shared by both tables: the clicked column, the order and its background work. In the review the order so far stays until the new one arrives, so rows do not jump while a rule is edited; a new reading in step 1 drops it, since its rows may be others.
- Step 1 sorts by the cells as prepared, also while the original is shown, so that switching between the two leaves every row in its place.

## 23. Plan: rules that read extracted columns, and cleaning the table (layer 4)

Status: rounds F1 to F3 built, released with 0.7.0; layer 4 planned, after a pause for real use. It comes from using splitter 0.6.1 on a column whose useful text sat between a fixed beginning and a fixed end, with noise around it and typos inside it.

### The idea

Two general tools instead of a feature per case:

- **Layer 3 takes text apart.** A rule can read the original column or a column another rule extracted. The block between the fixed beginning and end is then an ordinary value rule, and category and weight are read from that block.
- **Layer 4 cleans the finished table.** It changes values once they are sorted into their columns, where a comparison is between a few whole values instead of all words of a messy cell. It also covers what no earlier layer can: actions that read several columns.

| Layer | Works on | Job |
|---|---|---|
| 1 File | cells as read | read the file, prepare its cells |
| 2 Column | one column | judge it: keep or split |
| 3 Values | one cell | take text apart into columns |
| 4 Table | one finished row, compared with the others while deciding | clean the values |

Rejected on the way: sections with a start and an end field (a wrong end gives a plausible wrong value unnoticed), a list of headings (the columns at hand have none), one block per column (a special case that the first tool covers).

### Principles

- **The link sets the order in layer 3, not the list.** A rule names what it reads. Its place in the list decides only where its column stands. This refines "rules stay independent of each other" (section 21): a rule depends on the one column it names and on nothing else.
- **Layer 4 runs from top to bottom**, like the preparation in layer 1, and nothing of it flows back into layer 3.
- **Nothing is unified on its own.** splitter proposes, a person confirms, the recipe keeps the confirmed values. What is new in a later file is reported, not changed.
- **Decisions are saved, not repeated.** `apply` looks a value up; it never computes "the most frequent spelling" again. The same row gives the same output whatever other rows the file has, and `apply` still writes row by row.
- **General cases are features.** Plugins are out of scope here. If they come, they are for complex, specialised behaviour, never for a general case splitter should cover itself.

### Layer 3: "Liest aus"

- `source` of a step is the recipe's input column, as today, or the output column of an `extract_value` step of the same recipe. Chains may have any length; a circle is refused when the recipe is loaded and never offered in the window. Renaming a column renames it in the steps that read it.
- A step reads the **value as written** in the source column, so what the person sees there is what the rule gets. `^` and `$` are the ends of that value.
- An empty source gives the step's missing value and the status `source_empty`, never a second try on the original cell. It is not a warning of its own: the source column already reports why it is empty.
- Coverage of such a step counts the rows whose source is filled, and shows both numbers ("100 % of the rows with Block, 148 of 160"). The drift check uses the same base.
- Two steps can claim the same text only when they read the same source. The leftover column stays the leftover of the original cell; the text of a source column that no reading rule takes is listed in the window ("Übrig in Block"), so an unread part is not overlooked.
- The preview shows the source column instead of the original for a rule that reads one, with the match marked in it.
- Removing a step others read asks once: "Block und 2 Regeln entfernen", undone in one step. Editing it shows how many values of the reading rules change before it is accepted.
- Recipes that use it are written with `format_version = 2`, so an older splitter refuses them with a clear error. All others stay at 1 and give the same output.

**Suggestions.** Every text is searched once. The engine runs on the original column without the text that steps took, as today, and once more on each column the person chose to go on with ("Darin weitersuchen" on an extracted column). The list groups suggestions by what they read and does not rank the groups against each other. The minimum support is measured on the filled rows of the source. Proposal IDs include the source only when it is not the input column, so earlier declines keep working.

**Typo tolerance stays in layer 3**, because sorting needs it: a word with a typo has to reach its column before layer 4 can treat it. A word list writes the correct spelling, as today. A free regex writes the text as found; that is where layer 4 takes over. Editing the regex of a word list no longer loses the tolerance unnoticed: if the edited regex is still only a list of words (some deleted, some added), the step stays a word list and keeps its corrections; if not, the window says that typos are no longer recognised before the regex is used.

**As built.** `step_links.rs` holds what a recipe knows about its links (readers, reading order, following renames, refusing circles), `row_reading.rs` reads one row in that order, and `source_rows.rs` holds the texts of one source column for the suggestions. A few choices the plan left open:

- An own rule first reads the column of the rule that was open when it was started.
- Proposal IDs contain the ID of the extracting step, not its column name, so declines survive a rename.
- A flag whose source is empty stays empty instead of writing "no", since nothing was read.
- **Darin weitersuchen** stands beside a done step only while its column typically holds three words or more and is not searched; the details of every value step offer it. Starting and stopping are decisions, so Undo covers them; a reopened recipe searches the columns its rules read.
- A step others read cannot become yes/no or noise; the buttons are disabled and say why.
- The number of changed values in reading rules is counted on the sample, like the other figures of an open rule.

### Layer 4: actions

Every action has the same three parts: **the columns it decides by**, **the columns it writes**, and **a list of confirmed values**. It may use any column of the finished table: original ones, extracted ones and the leftover. It never adds, removes or reorders rows.

| Action | Decides by | Writes | Confirmed list |
|---|---|---|---|
| Replace | the cell itself | one or more columns | none: the operations of layer 1 |
| Unify the spelling | the cell itself | one or more columns | found spelling → spelling to write |
| One value per key | one or more **other** columns | one column | key and found spelling → value to write |

**Unify the spelling** compares whole values, not words. Naming several columns (Hersteller and Lieferant) gives them one common list, so that a firm is written the same in both.

**Replace is the whole toolbox of layer 1, not a smaller copy.** The same rule editor (text or regex with `$1`, whole cells only, the columns it covers, cells it would change counted while typing), the same ready-made rules (trim, spaces, non-breaking, invisible and control characters), the same **Zeichen…** list, and the same switching off, editing, moving and removing. The core already allows it: `Preparation::for_columns` takes any list of columns, so `Replace` holds a `PreparationRule` and compiles through it. In the window the rule list moves out of `ReadingScreen` into a part both screens use, and the rule editor counts over a table handed to it instead of over an `OpenedCsv`. Two differences: a new rule covers the selected column instead of all columns, since layer 4 is for precise changes; and what concerns reading the file (encoding, delimiter, header row, rows left out) stays in layer 1.

When to use which: layer 1 for what has to be clean *before* splitting, since every later rule sees it; layer 4 for what concerns only a finished column. The screen of layer 4 says so in one line.

### Actions over several columns: one value per key

Example: key `ID`, column `Name`.

| Row | ID | Name | after |
|---|---|---|---|
| 1 | 4711 | Müller GmbH | Müller GmbH |
| 2 | 4711 | Mueller GmbH | **Müller GmbH** |
| 3 | 4711 | *(empty)* | *(empty)*, or Müller GmbH with **Fill empty cells** |
| 4 | 4711 | Schmidt AG | Schmidt AG, reported |
| 5 | *(empty)* | Mueller GmbH | Mueller GmbH |

**Deciding (once, in the window).** splitter groups the rows by key and collects the different values of the target column with their rows. Keys with one value need no decision. The others fall into three classes:

1. *Same, written differently*: equal after ignoring case, umlaut spelling, spaces and punctuation. Ticked, the most frequent spelling preset.
2. *Similar*: within the edit limits of the typo tolerance, digits equal. Listed for a decision, not ticked.
3. *Different*: everything else, such as `Müller GmbH` and `Schmidt AG`, or two values whose digits differ (`IP54`, `IP55`). Probably a wrong key. Shown as a conflict, with the rows a click away; never proposed for unifying, but a person may still choose a value.

With equally frequent spellings none is preset. The value to write can also be typed.

**Applying (every time).** For each row: read the key; if it is empty, leave the row alone. Look up key and found value in the confirmed list; if it is there, write the confirmed value. Otherwise leave the cell as it is and count it:

- a key the list does not know, with one value: nothing to do;
- a key the list does not know, with several values in this file: reported as open;
- a known key with a spelling not confirmed yet: reported as open, with the value the list would suggest.

For the last two, `apply` keeps a tally per key while it writes the rows and adds the warnings at the end. The output itself does not depend on the tally.

**Several key columns** form one key together (Kunde and Standort); all of them must be filled. **Several target columns** (Name and Ort for one ID) are several actions, since each has its own list and its own conflicts. The key may be any column whose value determines another, so "wherever Kategorie is X, Norm is Y" is the same action with Kategorie as the key.

**Keys are compared exactly**: `0815` and `815` are different keys. A key that needs cleaning is cleaned by an action above. An action cannot write its own key column.

Not among the actions, because they calculate rather than need a decision, and R does them well: combining columns, arithmetic, conditions over several columns, removing duplicates, sorting, summing up.

**What is no key.** Values such as `0`, `9999` or `n/a` put unrelated rows under one key. A key value can be marked as *kein Schlüssel*; its rows are then left alone, like rows with an empty key. Keys with the most different values come first in the conflicts, where such placeholders show up. When a large share of the keys has conflicts, the window says that the column is probably no key.

**When a name changes.** A company is renamed: neither a typo nor a wrong key. The saved value of a key can be changed at any time ("ab jetzt heißt dieser Schlüssel …"); the former value becomes a confirmed spelling of the new one, so the conflict does not come back every month.

**Names from a master list.** The values to write can be preset from a CSV file with a key and a name column instead of the most frequent spelling. The list only presets: a found value that is *different* stays a conflict, or a wrong key would be hidden.

**A worklist for later files.** What is open in a new file is not only reported: the file opens with "7 offen" on layer 4. Values that are only written differently are confirmed together, similar ones one by one, conflicts are looked at.

**Columns that change in layer 3.** Renaming a column there renames it in the actions of layer 4 as well. An action whose column is gone is marked as such and offers another column; until then the file cannot be accepted, and `apply` refuses with that reason.

### Screen of layer 4

The rail gets a fourth step, **Tabelle**, shown as optional so that it does not look like unfinished work. Once every column is settled, **Datei annehmen** stays the recommended move and **Tabelle bereinigen** stands beside it.

```
Bereinigen, von oben nach unten             Schlüssel [ ID ▾ ] +    Spalte [ Name ▾ ]
 1 Schreibweise  Kategorie      9 Zellen    ☐ Leere Zellen füllen
 2 Ein Wert je Schlüssel
   ID → Name                   31 Zellen    Nur anders geschrieben 12 · Ähnlich 4 · Konflikte 3
 + Aktion                                   ☑ 4711   Müller GmbH (41) ← Mueller GmbH (3)
                                            ☑ 4720   Bosch AG (18)    ← BOSCH AG (2)
 Vorschau: Alle · Geändert 40 · Offen 7     ⚠ 4733   Müller GmbH (12) | Schmidt AG (1)   Zeilen
```

The preview is the finished table; changed cells are marked and show their former value on hover. Actions are switched off, edited, moved and removed as the rules of layer 1.

### Domain (core)

- `TableCleanup`: the ordered `CleanupAction`s of a file, saved as `<name>.cleanup.toml` beside the recipes. Not in a recipe, because a recipe belongs to one column and an action may read columns of several recipes.
- `CleanupAction`: `Replace`, `UnifySpelling` or `OneValuePerKey`. Each compiles to something with one task, `clean(&self, row: &mut TableRow)`, and says which columns it reads and writes; `TableCleanup::validate_against(headers)` checks that they exist. A new kind of action is a new variant, and plugins could one day be one.
- `ConfirmedValues`: the list, kept in the cleanup file while short and in a CSV file beside it for a key list, which can have thousands of entries; its fingerprint goes into the report, as with map files.
- `KeyGroups`: the values per key with their rows and class; used by the window to decide and by `apply` to report. It is held in memory per key, not per row.
- `ApplyJob` hands each composed row to the cleanup before writing it. The report lists per action the cells changed and what is open, with examples; `open_spellings` and `key_conflicts` are new warnings.
- The checklist names the file's cleanup and gets a higher format version, since an older splitter would skip the cleaning without a word. A later file of the folder with the same columns takes the cleanup over; open spellings or conflicts keep it from being accepted unseen. A changed cleanup reopens an accepted file.
- Decision log: every confirmation, change, exclusion and removal is logged with person, time, action and the number of values, but without the keys and names themselves, which may be personal data.
- CLI: `apply` uses the cleanup of the project's file, or the one given with `--cleanup`; `splitter test` compares after cleaning.

A key list with names of people is personal data in a file of its own. The window says where it is saved, so that it is not committed or passed on by accident.

### Rounds (each one shippable)

1. **F1, word lists:** an edited word list stays a word list, or the loss of the typo tolerance is shown.
2. **F2, "Liest aus":** `source` in core, status, coverage, claims, format version; the choice in the rule editor, the preview of the source column, removal with its readers.
3. **F3, suggestions in an extracted column.** Released together with F2: accepting a block should lead to its suggestions, not to an empty list.
   **Then a release and a pause:** F1 to F3 are used on real files before layer 4 is started, since use has changed this plan twice already.
4. **G1, layer 4 with one-column actions:** `TableCleanup`, Replace with the shared tools of layer 1, Unify the spelling, the screen, report, checklist, CLI.
5. **G2, one value per key:** `KeyGroups`, the three classes, values that are no key, changing a saved value, the key list file, fill empty cells, the worklist in later files.
6. **G3, names from a master list**, once G2 has proved itself.

Tests that decide whether it holds: a recipe without the new parts gives byte-identical output; the preview equals `apply` in both layers; the output of a row does not change when other rows are added or reordered; a circle, a missing column and a renamed source are refused or followed; nothing is changed that was not confirmed.

### Decisions (proposed answers agreed)

1. **Does layer 4 write into the original columns?** `ID` and `Name` usually are original columns. Proposed: yes, in the output, as the preparation of layer 1 does; the input file is never touched, and the report counts the changes.
2. **A known key with a new spelling in a later file: report or correct?** Proposed: report. A setting per action ("Neue ähnliche Schreibweisen übernehmen") can follow if confirming them every month proves tedious.
3. **Hide helper columns such as Block in the output?** Proposed: not at first; dropping one in R is a single line.
4. **Conflicts: does a file with key conflicts count as done?** Proposed: yes, with a warning. The conflict is in the data, and splitter cannot know which side is right.
