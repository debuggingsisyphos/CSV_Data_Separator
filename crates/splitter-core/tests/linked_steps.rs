mod support;

use splitter_core::{
    ApplyJob, ApplyOptions, ApplyReport, ColumnSample, CsvSource, DecisionLog, FieldStatus,
    FlagExtraction, InputSettings, PreviewRows, ProjectConfig, ReadingSettings, Recipe,
    ReviewSession, RuleDefinition, SessionInput, SortDirection, Step, StepId, StepKind,
    TableColumn, ValueExtraction,
};
use std::path::Path;
use support::SEMICOLON;

const COLUMN: &str = "Text";
const BLOCK: &str = "Block";
const BLOCK_PATTERN: &str = "Beschreibung:(.*?)Ende";
const WEIGHT_PATTERN: &str = r"(\d+) kg";
const MOTOR_PATTERN: &str = r"\bMotor\b";
const ROWS: usize = 120;
/// Every so many rows the text has no block, but a weight outside it.
const ROWS_PER_MISSING_BLOCK: usize = 6;

fn has_block(row: usize) -> bool {
    row % ROWS_PER_MISSING_BLOCK != 0
}

fn cell(row: usize) -> String {
    let part = ["Pumpe", "Motor", "Ventil", "Getriebe"][row % 4];
    if has_block(row) {
        format!(
            "Lager {} Tor {} kg Beschreibung: {part} mit {} kg Ende gesehen {}",
            row % 7,
            900 + row,
            10 + row % 5,
            row % 3
        )
    } else {
        format!("Lager {} Tor {} kg", row % 7, 900 + row)
    }
}

fn source() -> CsvSource {
    let cells: Vec<String> = (0..ROWS).map(cell).collect();
    CsvSource::from_bytes(
        "test.csv",
        format!("{COLUMN}\n{}\n", cells.join("\n")).as_bytes(),
        SEMICOLON,
        &ReadingSettings::default(),
    )
    .unwrap()
}

fn empty_recipe() -> Recipe {
    Recipe::new(
        "blocks",
        InputSettings::new(COLUMN, None, source().dialect()),
    )
}

fn value(name: &str, reads: &str, pattern: &str) -> Step {
    Step::ExtractValue(ValueExtraction::new(
        name,
        reads,
        RuleDefinition::pattern(pattern),
    ))
}

fn motor_flag(reads: &str) -> Step {
    Step::ExtractFlag(FlagExtraction::new(
        "Motor",
        reads,
        RuleDefinition::pattern(MOTOR_PATTERN),
    ))
}

/// The block, and a weight and a yes/no column read from it.
fn block_recipe() -> Recipe {
    let mut recipe = empty_recipe();
    recipe.add_step(value(BLOCK, COLUMN, BLOCK_PATTERN));
    recipe.add_step(value("Gewicht", BLOCK, WEIGHT_PATTERN));
    recipe.add_step(motor_flag(BLOCK));
    recipe
}

fn step_writing(recipe: &Recipe, column: &str) -> StepId {
    recipe
        .ordered_steps()
        .find(|(_, step)| step.output_column() == Some(column))
        .map(|(id, _)| id.clone())
        .unwrap()
}

/// The written rows by output column, and the report.
fn apply(recipe: &Recipe) -> (Vec<csv::StringRecord>, ApplyReport) {
    let input = source();
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let options = ApplyOptions {
        status_column: false,
        byte_order_mark: false,
        drift_tolerance: 0.05,
    };
    let mut output = Vec::new();
    let report = ApplyJob::new(recipe, &compiled, &input)
        .unwrap()
        .run(&mut output, &options)
        .unwrap()
        .into_single()
        .unwrap();
    let rows = csv::ReaderBuilder::new()
        .delimiter(SEMICOLON)
        .has_headers(false)
        .from_reader(output.as_slice())
        .records()
        .collect::<Result<_, _>>()
        .unwrap();
    (rows, report)
}

fn column(rows: &[csv::StringRecord], name: &str) -> Vec<String> {
    let place = rows[0].iter().position(|header| header == name).unwrap();
    rows[1..].iter().map(|row| row[place].to_string()).collect()
}

fn review(recipe: Recipe) -> ReviewSession {
    let input = source();
    let values = input.column_values(COLUMN).unwrap();
    let rows = values.len();
    let config = ProjectConfig::named("blocks");
    let sample = ColumnSample::evenly_spaced(COLUMN, values, config.proposals.sample_size);
    let log = DecisionLog::discarding(&config.log, &recipe.id);
    ReviewSession::start(
        &sample,
        SessionInput::describe(&input, rows),
        recipe,
        &config,
        Path::new("."),
        log,
        None,
    )
    .unwrap()
}

/// A review with the block accepted, and its step.
fn block_review() -> (ReviewSession, StepId) {
    let mut session = review(empty_recipe());
    let block = session
        .add_manual(StepKind::ExtractValue, BLOCK, BLOCK_PATTERN)
        .unwrap();
    (session, block)
}

fn accept_reading(session: &mut ReviewSession, reads: &str, name: &str, pattern: &str) -> StepId {
    session.start_manual_rule(StepKind::ExtractValue).unwrap();
    session.edit_pattern(pattern).unwrap();
    session.read_from(reads).unwrap();
    session.accept(name).unwrap()
}

#[test]
fn the_table_sorts_by_what_each_of_its_columns_shows() {
    let mut session = review(block_recipe());
    session.start_manual_rule(StepKind::ExtractValue).unwrap();
    session.edit_pattern(r"Tor (\d+)").unwrap();
    session.read_from(COLUMN).unwrap();
    let table = session.whole_column().unwrap();
    let sorted = |column: TableColumn, direction| {
        let order = table.sorted_by(&column, direction, || true).unwrap();
        assert_eq!(order.rows().len(), ROWS);
        order.rows().to_vec()
    };

    let weight = TableColumn::Value("Gewicht".to_string());
    let filled = (0..ROWS).filter(|&row| has_block(row)).count();
    for direction in [SortDirection::Ascending, SortDirection::Descending] {
        let rows = sorted(weight.clone(), direction);
        assert!(rows[..filled].iter().all(|&row| has_block(row)));
        let steps: Vec<usize> = rows[..filled].iter().map(|row| row % 5).collect();
        match direction {
            SortDirection::Ascending => assert!(steps.is_sorted()),
            SortDirection::Descending => assert!(steps.iter().rev().is_sorted()),
        }
    }
    let by_gate = sorted(TableColumn::Rule, SortDirection::Descending);
    assert!(
        by_gate.iter().rev().copied().eq(0..ROWS),
        "1000 follows 999"
    );
    assert!(!table.has(&TableColumn::Value("Gate".to_string())));
    assert!(
        table
            .sorted_by(&weight, SortDirection::Ascending, || false)
            .is_none()
    );
}

#[test]
fn a_step_reads_only_the_column_it_names() {
    let (rows, _) = apply(&block_recipe());
    let weights = column(&rows, "Gewicht");
    let motors = column(&rows, "Motor");
    for row in 0..ROWS {
        if has_block(row) {
            assert_eq!(weights[row], (10 + row % 5).to_string());
            assert_eq!(motors[row], if row % 4 == 1 { "1" } else { "0" });
        } else {
            assert_eq!(weights[row], "", "no second try on the whole cell");
            assert_eq!(motors[row], "", "neither yes nor no without a text");
        }
    }
}

#[test]
fn the_link_decides_the_order_and_not_the_list() {
    let recipe = block_recipe();
    let mut reversed = recipe.clone();
    reversed.order.reverse();
    let (expected, _) = apply(&recipe);
    let (rows, _) = apply(&reversed);
    for name in [BLOCK, "Gewicht", "Motor", "Text_Rest"] {
        assert_eq!(column(&rows, name), column(&expected, name), "{name}");
    }
    assert_eq!(&rows[0][1], "Motor", "the list decides where columns stand");
}

#[test]
fn steps_reading_an_extracted_column_leave_the_rest_of_the_cell_alone() {
    let mut block_only = empty_recipe();
    block_only.add_step(value(BLOCK, COLUMN, BLOCK_PATTERN));
    let (alone, _) = apply(&block_only);
    let (read, _) = apply(&block_recipe());
    assert_eq!(column(&read, "Text_Rest"), column(&alone, "Text_Rest"));
}

#[test]
fn columns_share_text_only_when_they_read_the_same_column() {
    let (_, report) = apply(&block_recipe());
    assert!(!report.has_warnings(), "{:?}", report.warnings);
    let mut twice = block_recipe();
    twice.add_step(value("Masse", BLOCK, WEIGHT_PATTERN));
    let (_, report) = apply(&twice);
    assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
}

#[test]
fn rows_without_the_source_are_counted_apart() {
    let (_, report) = apply(&block_recipe());
    let missing = (0..ROWS).filter(|&row| !has_block(row)).count();
    let [block, weight, _] = report.steps.as_slice() else {
        panic!("three columns")
    };
    assert_eq!(block.reads, None);
    assert_eq!(block.rows_read(), ROWS);
    assert_eq!(weight.reads.as_deref(), Some(BLOCK));
    assert_eq!(weight.rows_with(FieldStatus::SourceEmpty), missing);
    assert_eq!(weight.rows_read(), ROWS - missing);
    assert_eq!(weight.coverage, 1.0);
}

#[test]
fn chains_may_be_longer_than_one_link() {
    let mut recipe = empty_recipe();
    recipe.add_step(value("Zahl", "Angabe", r"\d+"));
    recipe.add_step(value("Angabe", BLOCK, r"\d+ kg"));
    recipe.add_step(value(BLOCK, COLUMN, BLOCK_PATTERN));
    let (rows, _) = apply(&recipe);
    assert_eq!(column(&rows, "Zahl")[1], "11");
}

#[test]
fn circles_and_columns_no_step_extracts_are_refused() {
    let message = |recipe: &Recipe| recipe.compile(Path::new(".")).unwrap_err().to_string();
    let mut circle = empty_recipe();
    circle.add_step(value("A", "B", "a"));
    circle.add_step(value("B", "A", "b"));
    assert!(message(&circle).contains("circle"));
    let mut own = empty_recipe();
    own.add_step(value("A", "A", "a"));
    assert!(message(&own).contains("circle"));
    let mut unknown = empty_recipe();
    unknown.add_step(value("A", "Blok", "a"));
    assert!(message(&unknown).contains("'Blok'"));
    let mut flag = empty_recipe();
    flag.add_step(motor_flag(COLUMN));
    flag.add_step(value("A", "Motor", "a"));
    assert!(message(&flag).contains("'Motor'"));
}

#[test]
fn only_recipes_with_links_need_the_newer_format() {
    let mut recipe = empty_recipe();
    let block = recipe.add_step(value(BLOCK, COLUMN, BLOCK_PATTERN));
    assert!(recipe.to_toml().contains("format_version = 1"));
    let weight = recipe.add_step(value("Gewicht", BLOCK, WEIGHT_PATTERN));
    let text = recipe.to_toml();
    assert!(text.contains("format_version = 2"));
    assert_eq!(
        Recipe::from_toml(&text, Path::new("blocks.toml")).unwrap(),
        recipe
    );
    recipe.remove_step(&weight).unwrap();
    assert!(recipe.to_toml().contains("format_version = 1"));
    assert!(recipe.steps.contains_key(&block));
}

#[test]
fn readers_follow_a_renamed_column() {
    let mut session = review(block_recipe());
    let block = step_writing(session.recipe(), BLOCK);
    session.edit_step(&block).unwrap();
    assert!(session.check_column_name("Gewicht").is_err());
    session.accept("Beschreibung").unwrap();
    let weight = step_writing(session.recipe(), "Gewicht");
    assert_eq!(session.recipe().steps[&weight].source(), "Beschreibung");
    let (rows, _) = apply(session.recipe());
    assert_eq!(column(&rows, "Gewicht")[1], "11");
}

#[test]
fn a_column_others_read_stays_a_column_of_text() {
    let mut session = review(block_recipe());
    let block = step_writing(session.recipe(), BLOCK);
    let before = session.recipe().clone();
    session.edit_step(&block).unwrap();
    session.set_kind(StepKind::ExtractFlag).unwrap();
    assert!(session.accept(BLOCK).is_err());
    assert_eq!(session.recipe(), &before);
}

#[test]
fn removing_a_step_removes_its_readers_and_one_undo_brings_all_back() {
    let mut session = review(block_recipe());
    let before = session.recipe().clone();
    let block = step_writing(&before, BLOCK);
    assert_eq!(before.readers_of(&block).len(), 2);
    session.remove_step(&block).unwrap();
    assert!(session.recipe().steps.is_empty());
    session.undo().unwrap();
    assert_eq!(session.recipe(), &before);
}

#[test]
fn a_rule_can_read_only_columns_that_do_not_depend_on_it() {
    let mut session = review(block_recipe());
    assert_eq!(session.readable_columns(), [COLUMN, BLOCK, "Gewicht"]);
    let block = step_writing(session.recipe(), BLOCK);
    session.edit_step(&block).unwrap();
    assert_eq!(session.readable_columns(), [COLUMN]);
    assert!(session.read_from("Gewicht").is_err());
}

#[test]
fn editing_a_step_tells_which_columns_get_other_values() {
    let mut session = review(block_recipe());
    let block = step_writing(session.recipe(), BLOCK);
    session.edit_step(&block).unwrap();
    assert!(session.changed_readers().unwrap().is_empty());
    session.edit_pattern("Beschreibung:(.*?)kg").unwrap();
    let changes = session.changed_readers().unwrap();
    let filled = (0..ROWS).filter(|&row| has_block(row)).count();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(
        (changes[0].column.as_str(), changes[0].rows),
        ("Gewicht", filled)
    );
}

#[test]
fn a_searched_column_gets_suggestions_of_its_own() {
    let (mut session, block) = block_review();
    let on_input: Vec<_> = session
        .open_proposals()
        .map(|open| open.id.clone())
        .collect();
    assert!(session.open_proposals().all(|open| open.source == COLUMN));
    session.search_in(&block).unwrap();
    let current = session
        .current()
        .and_then(|draft| draft.proposal())
        .unwrap();
    assert_eq!(current.source, BLOCK, "the review goes on in the block");
    let (in_block, still_on_input): (Vec<_>, Vec<_>) = session
        .open_proposals()
        .partition(|open| open.source == BLOCK);
    let weight = in_block
        .iter()
        .find(|open| open.candidate.rule.describe().contains("kg"))
        .expect("the weight is proposed in the block");
    assert_eq!(weight.stats.coverage, 1.0, "of the rows with a block");
    let mut known: Vec<_> = still_on_input.iter().map(|open| open.id.clone()).collect();
    let mut expected = on_input;
    known.sort();
    expected.sort();
    assert_eq!(known, expected, "suggestions add up");
    session.stop_searching_in(&block).unwrap();
    assert!(session.open_proposals().all(|open| open.source == COLUMN));
    session.undo().unwrap();
    assert!(session.searches_in(&block));
}

#[test]
fn accepted_suggestions_read_the_column_they_were_found_in() {
    let (mut session, block) = block_review();
    session.search_in(&block).unwrap();
    session.accept("Gefunden").unwrap();
    let found = step_writing(session.recipe(), "Gefunden");
    assert_eq!(session.recipe().steps[&found].source(), BLOCK);
    let next = session
        .current()
        .and_then(|draft| draft.proposal())
        .unwrap();
    assert_eq!(next.source, BLOCK, "the review stays in the block");
}

#[test]
fn a_declined_suggestion_stays_declined_when_its_column_is_renamed() {
    let (mut session, block) = block_review();
    session.search_in(&block).unwrap();
    let declined = session
        .current()
        .and_then(|draft| draft.proposal())
        .unwrap()
        .id
        .clone();
    session.hard_decline().unwrap();
    session.edit_step(&block).unwrap();
    session.accept("Beschreibung").unwrap();
    assert!(
        session
            .open_proposals()
            .any(|open| open.source == "Beschreibung")
    );
    assert!(session.open_proposals().all(|open| open.id != declined));
}

#[test]
fn a_reopened_recipe_searches_the_columns_its_rules_read() {
    let session = review(block_recipe());
    assert!(session.searches_in(&step_writing(session.recipe(), BLOCK)));
    let residuals = session.searched_residuals();
    let [(column, residual)] = residuals.as_slice() else {
        panic!("one searched column")
    };
    assert_eq!(column.name, BLOCK);
    let left: Vec<&str> = residual
        .top_tokens
        .iter()
        .map(|token| token.value.as_str())
        .collect();
    assert!(
        left.contains(&"Pumpe") && !left.contains(&"Motor"),
        "{left:?}"
    );
}

#[test]
fn the_review_shows_what_apply_writes_from_an_extracted_column() {
    let (mut session, _) = block_review();
    session.start_manual_rule(StepKind::ExtractValue).unwrap();
    session.edit_pattern(WEIGHT_PATTERN).unwrap();
    session.read_from(BLOCK).unwrap();
    let fill = session.rows_with_source().unwrap();
    let filled = (0..ROWS).filter(|&row| has_block(row)).count();
    assert_eq!((fill.filled, fill.rows), (filled, ROWS));
    let whole = session.whole_column().unwrap();
    let shown: Vec<String> = (0..ROWS)
        .map(|row| whole.row(row).proposed.unwrap().value)
        .collect();
    let first = whole.row(1);
    assert_eq!(first.read_text(), first.values[0].value);
    assert_eq!(&first.read_text()[first.proposal_spans[0].clone()], "11 kg");
    let outcomes = whole.outcomes(|| true).unwrap();
    assert_eq!(
        outcomes.rows_of(PreviewRows::WithoutMatch),
        Some([].as_slice()),
        "rows without a block are not rows without a match"
    );
    session.accept("Gewicht").unwrap();
    let (rows, _) = apply(session.recipe());
    assert_eq!(shown, column(&rows, "Gewicht"));
}

#[test]
fn a_rule_reading_an_extracted_column_adds_nothing_to_the_split_text() {
    let (mut session, _) = block_review();
    let before = session.split_progress().share;
    accept_reading(&mut session, BLOCK, "Gewicht", WEIGHT_PATTERN);
    assert_eq!(session.split_progress().share, before);
}
