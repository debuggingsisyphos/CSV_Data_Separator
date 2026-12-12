mod support;

use splitter_core::{
    ColumnSample, CsvSource, DecisionLog, DialectOverrides, InputSettings, OnMultiple,
    ProjectConfig, ProposalId, Recipe, ReviewSession, SessionInput, StepKind, ValuePrivacy,
    ValueRange,
};
use std::path::Path;
use support::{SEMICOLON, demo_path};

const SOURCE_COLUMN: &str = "Bezeichnung";
const KEY_COLUMN: &str = "Artikelnummer";
const PROCESSORS: &str = "processors_de.csv";
const NOTEBOOKS: &str = "notebooks_de.csv";
const GOLD_MISSING_VALUE: &str = "NA";

struct DemoInput {
    source: CsvSource,
    sample: ColumnSample,
    rows: usize,
}

impl DemoInput {
    fn load(file_name: &str) -> Self {
        let source = CsvSource::open(
            &demo_path(file_name),
            SEMICOLON,
            DialectOverrides::default(),
        )
        .expect("demo file opens");
        let values = source.column_values(SOURCE_COLUMN).unwrap();
        let rows = values.len();
        let sample = ColumnSample::evenly_spaced(
            SOURCE_COLUMN,
            values,
            ProjectConfig::named("demo").proposals.sample_size,
        );
        Self {
            source,
            sample,
            rows,
        }
    }

    fn new_recipe(&self) -> Recipe {
        Recipe::new(
            "demo",
            InputSettings::new(
                SOURCE_COLUMN,
                Some(KEY_COLUMN.to_string()),
                self.source.dialect(),
            ),
        )
    }

    fn review(&self, recipe: Recipe) -> ReviewSession {
        let config = ProjectConfig::named("demo");
        let log = DecisionLog::discarding(&config.log, &recipe.id);
        self.review_with_log(recipe, &config, log)
    }

    fn review_with_log(
        &self,
        recipe: Recipe,
        config: &ProjectConfig,
        log: DecisionLog,
    ) -> ReviewSession {
        ReviewSession::start(
            &self.sample,
            SessionInput::describe(&self.source, self.rows),
            recipe,
            config,
            Path::new("."),
            log,
        )
        .expect("session starts")
    }
}

fn current_display(session: &ReviewSession) -> String {
    session
        .current()
        .map(|draft| draft.proposal().candidate.display.clone())
        .unwrap_or_default()
}

fn current_id(session: &ReviewSession) -> ProposalId {
    session
        .current()
        .expect("a proposal is open")
        .proposal()
        .id
        .clone()
}

fn advance_to(session: &mut ReviewSession, display: &str) {
    for _ in 0..=session.queue_len() {
        if current_display(session) == display {
            return;
        }
        session.skip().unwrap();
    }
    panic!("no proposal displayed as '{display}'");
}

fn accept(session: &mut ReviewSession, display: &str, name: &str) {
    advance_to(session, display);
    session.accept(name).unwrap();
}

fn expected_columns(gold_file: &str, columns: &[&str]) -> Vec<(String, Vec<String>)> {
    let gold = CsvSource::open(
        &demo_path(gold_file),
        SEMICOLON,
        DialectOverrides::default(),
    )
    .unwrap();
    let source_index = gold.column_index(SOURCE_COLUMN).unwrap();
    let indices: Vec<usize> = columns
        .iter()
        .map(|column| gold.column_index(column).unwrap())
        .collect();
    gold.records()
        .map(|record| {
            let record = record.unwrap();
            let expected = indices.iter().map(|index| record[*index].clone()).collect();
            (record[source_index].clone(), expected)
        })
        .collect()
}

fn assert_recipe_reproduces(
    recipe: &Recipe,
    gold_file: &str,
    columns: &[&str],
    residual_is_model: bool,
) {
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let output_columns = compiled.output_columns();
    for (cell, expected) in expected_columns(gold_file, columns) {
        let split = compiled.split(&cell);
        for (column, expected_value) in columns.iter().zip(&expected) {
            let Some(position) = output_columns.iter().position(|name| name == column) else {
                assert!(residual_is_model, "column {column} was never accepted");
                assert_eq!(
                    split.residual.text(),
                    expected_value,
                    "residual of '{cell}'"
                );
                continue;
            };
            assert_eq!(
                &split.fields[position].value, expected_value,
                "{column} of '{cell}'"
            );
        }
    }
}

#[test]
fn reviewing_the_processor_demo_reproduces_its_gold_file() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    accept(&mut session, "Intel | AMD", "Hersteller");
    accept(&mut session, "[number] C", "Kerne");
    accept(&mut session, "[number] T", "Threads");
    accept(&mut session, "[number] GHz", "Takt_GHz");
    accept(&mut session, "boxed | tray", "Verpackung");
    let recipe = session.finish().unwrap();
    assert_recipe_reproduces(
        &recipe,
        "processors_de.gold.csv",
        &["Hersteller", "Kerne", "Threads", "Takt_GHz", "Verpackung"],
        false,
    );
}

#[test]
fn reviewing_the_notebook_demo_leaves_the_model_name_as_residual() {
    let input = DemoInput::load(NOTEBOOKS);
    let mut session = input.review(input.new_recipe());
    accept(&mut session, "Dell | HP | Lenovo", "Hersteller");
    accept(&mut session, "[letters][number]-[number][letters]", "CPU");
    for (name, min, max) in [("RAM_GB", 2.0, 128.0), ("SSD_GB", 129.0, 8192.0)] {
        advance_to(&mut session, "[number] GB");
        session.set_range(Some(ValueRange { min, max })).unwrap();
        session.set_missing_value(GOLD_MISSING_VALUE).unwrap();
        session.accept(name).unwrap();
    }
    accept(&mut session, "[number]\"", "Display_Zoll");
    session
        .add_manual(
            StepKind::ExtractValue,
            "Betriebssystem",
            r"(?i)\b{start-half}(?:Win11\s+(?:Pro|Home)|ohne\s+Betriebssystem)\b{end-half}",
        )
        .unwrap();
    for leftover in ["RAM", "SSD"] {
        advance_to(&mut session, leftover);
        session.ignore().unwrap();
    }
    let hint = session
        .residual_hint()
        .expect("the model name is the only leftover");
    assert!(hint.non_empty_share > 0.99);
    session.name_residual("Modell").unwrap();
    assert!(session.residual_hint().is_none());
    let recipe = session.finish().unwrap();
    assert_recipe_reproduces(
        &recipe,
        "notebooks_de.gold.csv",
        &["Hersteller", "CPU", "RAM_GB", "SSD_GB", "Modell"],
        true,
    );
}

#[test]
fn residual_hint_stays_quiet_while_leftovers_are_scattered() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    assert!(
        session.residual_hint().is_none(),
        "no hint before the first step"
    );
    accept(&mut session, "[number] C", "Kerne");
    assert!(session.residual_hint().is_none());
}

#[test]
fn hard_declined_proposals_never_reappear_even_after_resuming() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    let declined = current_id(&session);
    session.hard_decline().unwrap();
    for _ in 0..session.queue_len() {
        assert_ne!(current_id(&session), declined);
        session.skip().unwrap();
    }
    let recipe = session.finish().unwrap();
    assert!(recipe.is_declined(&declined));
    let resumed = input.review(recipe);
    assert_ne!(current_id(&resumed), declined);
}

#[test]
fn soft_declined_proposals_return_in_the_next_session() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    let declined = current_id(&session);
    session.soft_decline().unwrap();
    assert_ne!(current_id(&session), declined);
    let recipe = session.finish().unwrap();
    assert!(!recipe.is_declined(&declined));
    assert_eq!(current_id(&input.review(recipe)), declined);
}

#[test]
fn skipped_proposals_move_to_the_end_of_the_queue() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    let skipped = current_id(&session);
    let queue_len = session.queue_len();
    session.skip().unwrap();
    assert_ne!(current_id(&session), skipped);
    for _ in 1..queue_len {
        session.skip().unwrap();
    }
    assert_eq!(current_id(&session), skipped);
}

#[test]
fn undo_reverts_the_last_decision_of_any_kind() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    let first = current_id(&session);
    session.accept("Kerne").unwrap();
    session.hard_decline().unwrap();
    session.undo().unwrap();
    assert!(session.recipe().declined.is_empty());
    assert_eq!(session.recipe().steps.len(), 1);
    session.undo().unwrap();
    assert!(session.recipe().steps.is_empty());
    assert_eq!(current_id(&session), first);
    assert!(session.undo().is_err(), "nothing left to undo");
}

#[test]
fn resuming_a_recipe_keeps_its_steps_and_proposes_only_uncovered_text() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    let accepted = current_id(&session);
    session.accept("Kerne").unwrap();
    let recipe = session.finish().unwrap();
    let mut resumed = input.review(recipe);
    assert_eq!(resumed.recipe().output_columns(), vec!["Kerne"]);
    for _ in 0..resumed.queue_len() {
        assert_ne!(current_id(&resumed), accepted);
        resumed.skip().unwrap();
    }
}

#[test]
fn column_names_must_be_new_and_non_empty() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    assert!(session.accept("  ").is_err());
    assert!(session.accept("Preis").is_err(), "an input column");
    session.accept("Kerne").unwrap();
    assert!(session.accept("Kerne").is_err(), "an accepted column");
    assert!(
        session.accept("Bezeichnung_Rest").is_err(),
        "the residual column"
    );
}

#[test]
fn editing_the_pattern_updates_the_statistics_and_rejects_invalid_regexes() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    advance_to(&mut session, "[number] GHz");
    let proposed_rows = session.current().unwrap().stats().matched_rows;
    assert!(session.edit_pattern("(unclosed").is_err());
    assert!(!session.current().unwrap().is_edited());
    session.edit_pattern(r"(\d+(?:,\d+)?)\s?GHz").unwrap();
    let draft = session.current().unwrap();
    assert!(draft.is_edited());
    assert_eq!(draft.stats().matched_rows, proposed_rows);
    assert_eq!(draft.stats().top_values, draft.proposal().stats.top_values);
}

#[test]
fn unless_patterns_remove_overlapping_matches() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    advance_to(&mut session, "Kühler");
    let before = session.current().unwrap().stats().matched_rows;
    session.set_unless(Some(r"ohne\s+Kühler")).unwrap();
    let after = session.current().unwrap().stats().matched_rows;
    assert!(0 < after && after < before);
}

#[test]
fn ranges_and_on_multiple_resolve_ambiguous_values() {
    let input = DemoInput::load(NOTEBOOKS);
    let mut session = input.review(input.new_recipe());
    advance_to(&mut session, "[number] GB");
    assert!(session.current().unwrap().stats().ambiguous_rows > 0);
    let suggested = session.suggested_range().unwrap().expect("numeric values");
    assert!(suggested.min <= 8.0 && suggested.max >= 1024.0);
    session.set_on_multiple(OnMultiple::First).unwrap();
    session
        .set_range(Some(ValueRange {
            min: 2.0,
            max: 128.0,
        }))
        .unwrap();
    let stats = session.current().unwrap().stats();
    assert_eq!(stats.ambiguous_rows, 0);
    assert!(
        stats
            .top_values
            .iter()
            .all(|count| count.value.parse::<f64>().unwrap() <= 128.0)
    );
    assert!(
        session
            .set_range(Some(ValueRange { min: 9.0, max: 1.0 }))
            .is_err()
    );
}

#[test]
fn category_vocabularies_can_be_narrowed_before_accepting() {
    let input = DemoInput::load(NOTEBOOKS);
    let mut session = input.review(input.new_recipe());
    advance_to(&mut session, "Dell | HP | Lenovo");
    let vocabulary = session.vocabulary().unwrap();
    assert!(vocabulary.iter().all(|entry| entry.kept && entry.rows > 0));
    session
        .keep_values(&["Dell".to_string(), "HP".to_string()])
        .unwrap();
    let narrowed = session.vocabulary().unwrap();
    assert!(
        !narrowed
            .iter()
            .find(|entry| entry.value == "Lenovo")
            .unwrap()
            .kept
    );
    assert!(session.keep_values(&[]).is_err());
}

#[test]
fn alternatives_can_replace_the_current_proposal() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    advance_to(&mut session, "[number] C");
    let alternatives = session.alternatives().len();
    assert!(alternatives > 0);
    let first = current_id(&session);
    session.next_alternative().unwrap();
    assert_ne!(current_id(&session), first);
    assert_eq!(session.alternatives().len(), alternatives);
}

#[test]
fn proposals_are_deterministic() {
    let input = DemoInput::load(NOTEBOOKS);
    let walk = |mut session: ReviewSession| {
        let mut seen = Vec::new();
        for _ in 0..session.queue_len() {
            let draft = session.current().unwrap();
            seen.push((draft.proposal().id.clone(), draft.proposal().score));
            session.skip().unwrap();
        }
        seen
    };
    assert_eq!(
        walk(input.review(input.new_recipe())),
        walk(input.review(input.new_recipe()))
    );
}

#[test]
fn decision_log_records_features_and_respects_privacy() {
    let input = DemoInput::load(PROCESSORS);
    let directory = tempfile::tempdir().unwrap();
    let mut config = ProjectConfig::named("demo");
    config.log.user = "analyst".to_string();
    config.log.values = ValuePrivacy::Hashed;
    let recipe = input.new_recipe();
    let log = DecisionLog::in_directory(directory.path(), &config.log, &recipe.id).unwrap();
    let log_path = log.path().unwrap().to_path_buf();
    let mut session = input.review_with_log(recipe, &config, log);
    session.accept("Kerne").unwrap();
    session.soft_decline().unwrap();
    session.undo().unwrap();
    session.finish().unwrap();

    let file_name = log_path.file_name().unwrap().to_string_lossy().to_string();
    assert!(file_name.contains("_analyst_ses_") && file_name.ends_with(".jsonl"));
    let records: Vec<serde_json::Value> = std::fs::read_to_string(&log_path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let events: Vec<&str> = records
        .iter()
        .map(|record| record["event"].as_str().unwrap())
        .collect();
    assert_eq!(events.first(), Some(&"session_start"));
    assert_eq!(events.last(), Some(&"session_end"));
    let decisions: Vec<&str> = records
        .iter()
        .filter_map(|record| record["decision"].as_str())
        .collect();
    assert_eq!(decisions, ["accept", "soft_decline", "undo"]);
    let accepted = records
        .iter()
        .find(|record| record["decision"] == "accept")
        .unwrap();
    assert_eq!(accepted["column_name"], "Kerne");
    assert_eq!(accepted["user"], "analyst");
    assert_eq!(accepted["schema"], 1);
    assert_eq!(accepted["proposal"]["rank"], 1);
    let example = accepted["proposal"]["stats"]["examples"][0]
        .as_str()
        .unwrap();
    assert!(
        example.len() == 64
            && example
                .chars()
                .all(|character| character.is_ascii_hexdigit())
    );
}

#[test]
fn decision_log_can_leave_out_cell_values() {
    let input = DemoInput::load(PROCESSORS);
    let directory = tempfile::tempdir().unwrap();
    let mut config = ProjectConfig::named("demo");
    config.log.values = ValuePrivacy::None;
    let recipe = input.new_recipe();
    let log = DecisionLog::in_directory(directory.path(), &config.log, &recipe.id).unwrap();
    let log_path = log.path().unwrap().to_path_buf();
    let mut session = input.review_with_log(recipe, &config, log);
    session.accept("Kerne").unwrap();
    session.finish().unwrap();
    let text = std::fs::read_to_string(log_path).unwrap();
    assert!(!text.contains("examples") && !text.contains("top_values"));
}
