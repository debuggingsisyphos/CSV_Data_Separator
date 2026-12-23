mod support;

use splitter_core::{
    ApplyJob, ApplyOptions, ColumnSample, CompiledRecipe, CsvSource, DecimalMark, DecisionLog,
    GoldStandard, InputSettings, OnMultiple, Origin, PreviewRows, ProjectConfig, ProposalId,
    ReadingSettings, Recipe, ReviewSession, RuleDefinition, SessionInput, Span, Step, StepKind,
    ValuePrivacy, ValueRange,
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
            &ReadingSettings::default(),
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
            None,
        )
        .expect("session starts")
    }
}

fn current_display(session: &ReviewSession) -> String {
    session
        .current()
        .map(|draft| draft.proposal().unwrap().candidate.display.clone())
        .unwrap_or_default()
}

fn current_id(session: &ReviewSession) -> ProposalId {
    session
        .current()
        .expect("a proposal is open")
        .proposal()
        .unwrap()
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

fn column_accuracies(recipe: &Recipe, gold_file: &str) -> Vec<(String, f64)> {
    let gold_source = CsvSource::open(
        &demo_path(gold_file),
        SEMICOLON,
        &ReadingSettings::default(),
    )
    .unwrap();
    let gold = GoldStandard::read(&gold_source, recipe).unwrap();
    let compiled = recipe.compile(Path::new(".")).unwrap();
    gold.evaluate(recipe, &compiled)
        .columns
        .into_iter()
        .map(|column| (column.column, column.accuracy))
        .collect()
}

fn assert_columns_match_gold(recipe: &Recipe, gold_file: &str, columns: &[&str]) {
    let accuracies = column_accuracies(recipe, gold_file);
    for column in columns {
        let accuracy = accuracies
            .iter()
            .find(|(name, _)| name == column)
            .map(|(_, accuracy)| *accuracy);
        assert_eq!(accuracy, Some(1.0), "accuracy of {column}");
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
    assert_columns_match_gold(
        &recipe,
        "processors_de.gold.csv",
        &["Hersteller", "Kerne", "Threads", "Takt_GHz", "Verpackung"],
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
        session
            .set_range(Some(ValueRange::between(min, max)))
            .unwrap();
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
    assert_columns_match_gold(
        &recipe,
        "notebooks_de.gold.csv",
        &["Hersteller", "CPU", "RAM_GB", "SSD_GB", "Modell"],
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
    assert_eq!(
        draft.stats().top_values,
        draft.proposal().unwrap().stats.top_values
    );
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
        .set_range(Some(ValueRange::between(2.0, 128.0)))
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
            .set_range(Some(ValueRange::between(9.0, 1.0)))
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
fn a_category_ignored_as_noise_removes_only_its_kept_values() {
    let input = DemoInput::load(NOTEBOOKS);
    let mut session = input.review(input.new_recipe());
    advance_to(&mut session, "Dell | HP | Lenovo");
    session
        .keep_values(&["Dell".to_string(), "HP".to_string()])
        .unwrap();
    session.ignore().expect("a category can be ignored");
    session.recipe().validate_structure().unwrap();
    let preview = session.preview(input.rows, PreviewRows::All).unwrap();
    let residual_of = |maker: &str| {
        preview
            .rows
            .iter()
            .find(|row| row.original.starts_with(maker))
            .map(|row| row.residual.clone())
            .unwrap()
    };
    assert!(!residual_of("Dell").contains("Dell"));
    assert!(residual_of("Lenovo").contains("Lenovo"));
}

#[test]
fn alternatives_can_replace_the_current_proposal() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    advance_to(&mut session, "Core | Ryzen");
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
            seen.push((
                draft.proposal().unwrap().id.clone(),
                draft.proposal().unwrap().score,
            ));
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
    assert_eq!(accepted["schema"], 6);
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

#[test]
fn preview_marks_what_the_recipe_and_the_proposal_take() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    accept(&mut session, "[number] C", "Kerne");
    advance_to(&mut session, "[number] T");
    let preview = session.preview(1, PreviewRows::All).unwrap();
    let row = &preview.rows[0];
    let marked = |spans: &[Span]| -> Vec<String> {
        spans
            .iter()
            .map(|span| row.original[span.clone()].to_string())
            .collect()
    };
    assert!(row.original.contains("4C/8T"), "{}", row.original);
    assert_eq!(marked(&row.recipe_spans), ["4C"]);
    assert_eq!(marked(&row.proposal_spans), ["8T"]);
    assert!(
        !row.residual.contains("4C") && !row.residual.contains("8T"),
        "the residual is shown as after accepting: {}",
        row.residual
    );
    assert_eq!(
        row.proposed.as_ref().map(|field| field.value.as_str()),
        Some("8")
    );
}

#[test]
fn proposals_suggest_a_column_name_from_their_unit_or_word() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    advance_to(&mut session, "[number] GHz");
    let suggested = |session: &ReviewSession| {
        session
            .current()
            .and_then(|draft| draft.proposal().unwrap().candidate.suggested_name.clone())
    };
    assert_eq!(suggested(&session).as_deref(), Some("GHz"));
    advance_to(&mut session, "boxed | tray");
    assert_eq!(suggested(&session), None);
}

#[test]
fn any_open_proposal_can_be_taken_out_of_order() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    let last = session
        .open_proposals()
        .last()
        .expect("proposals are open")
        .clone();
    session.focus(&last.id).unwrap();
    assert_eq!(current_id(&session), last.id);
    assert_eq!(session.decisions(), 0, "choosing an item is not a decision");
}

#[test]
fn a_step_can_be_removed_and_the_removal_undone() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    accept(&mut session, "[number] C", "Kerne");
    let (step_id, _) = session.recipe().ordered_steps().next().unwrap();
    let step_id = step_id.clone();
    session.remove_step(&step_id).unwrap();
    assert!(session.recipe().steps.is_empty());
    assert!(session.remove_step(&step_id).is_err());
    session.undo().unwrap();
    assert_eq!(session.recipe().output_columns(), ["Kerne"]);
}

#[test]
fn split_progress_grows_with_every_accepted_column() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    let before = session.split_progress();
    assert_eq!(before.share, 0.0);
    advance_to(&mut session, "[number] C");
    let expected = session.split_progress().if_accepted.unwrap();
    session.accept("Kerne").unwrap();
    let after = session.split_progress().share;
    assert!(after > 0.0 && after < 1.0, "{after}");
    assert!((after - expected).abs() < 1e-9);
    session.name_residual("Modell").unwrap();
    assert_eq!(session.split_progress().share, 1.0);
}

#[test]
fn declined_proposals_are_listed_for_the_session() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    let first = current_display(&session);
    session.soft_decline().unwrap();
    let second = current_display(&session);
    session.hard_decline().unwrap();
    let declined: Vec<(&str, bool)> = session
        .declined()
        .iter()
        .map(|declined| (declined.display.as_str(), declined.for_good))
        .collect();
    assert_eq!(declined, [(first.as_str(), false), (second.as_str(), true)]);
}

#[test]
fn preview_can_show_only_rows_without_a_match() {
    let input = DemoInput::load(NOTEBOOKS);
    let mut session = input.review(input.new_recipe());
    let partial = session
        .open_proposals()
        .find(|proposal| proposal.stats.coverage < 1.0)
        .expect("some proposal misses rows")
        .id
        .clone();
    session.focus(&partial).unwrap();
    let without_match = session.preview(5, PreviewRows::WithoutMatch).unwrap();
    assert!(!without_match.rows.is_empty());
    assert!(
        without_match
            .rows
            .iter()
            .all(|row| row.proposal_spans.is_empty())
    );
    let spread = session.preview(5, PreviewRows::All).unwrap();
    assert_eq!(spread.rows.len(), 5);
}

/// A decision log that fails while its switch is on, like a full disk.
struct FailingSink {
    failing: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl splitter_core::DecisionSink for FailingSink {
    fn record(&mut self, _record: &splitter_core::LogRecord) -> splitter_core::Result<()> {
        if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(splitter_core::SplitterError::decision(
                "the log cannot be written",
            ));
        }
        Ok(())
    }
}

#[test]
fn a_decision_whose_log_entry_fails_leaves_the_session_as_it_was() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let demo = DemoInput::load(NOTEBOOKS);
    let config = ProjectConfig::named("demo");
    let recipe = demo.new_recipe();
    let failing = std::sync::Arc::new(AtomicBool::new(false));
    let sink = FailingSink {
        failing: failing.clone(),
    };
    let log = DecisionLog::new(Box::new(sink), &config.log, &recipe.id);
    let mut session = demo.review_with_log(recipe, &config, log);
    session.accept("Erstes").unwrap();

    let observe = |session: &ReviewSession| {
        (
            session.recipe().clone(),
            session.decisions(),
            session.can_undo(),
            session.queue_len(),
            session
                .current()
                .map(|draft| draft.proposal().unwrap().id.clone()),
            session.residual_summary(),
        )
    };
    let before = observe(&session);
    failing.store(true, Ordering::SeqCst);
    assert!(session.accept("Zweites").is_err());
    assert_eq!(observe(&session), before);
    assert!(session.skip().is_err());
    assert_eq!(observe(&session), before);
    assert!(session.name_residual("Rest").is_err());
    assert_eq!(observe(&session), before);
    assert!(session.undo().is_err());
    assert_eq!(observe(&session), before);

    failing.store(false, Ordering::SeqCst);
    session.undo().unwrap();
    assert!(session.recipe().steps.is_empty());
}

fn session_over(values: &[&str]) -> ReviewSession {
    let text = format!("{SOURCE_COLUMN}\n{}\n", values.join("\n"));
    let source = CsvSource::from_bytes(
        "values.csv",
        text.as_bytes(),
        SEMICOLON,
        &ReadingSettings::default(),
    )
    .unwrap();
    let column = source.column_values(SOURCE_COLUMN).unwrap();
    let rows = column.len();
    let sample = ColumnSample::evenly_spaced(SOURCE_COLUMN, column, rows);
    let recipe = Recipe::new(
        "values",
        InputSettings::new(SOURCE_COLUMN, None, source.dialect()),
    );
    let config = ProjectConfig::named("demo");
    let log = DecisionLog::discarding(&config.log, &recipe.id);
    ReviewSession::start(
        &sample,
        SessionInput::describe(&source, rows),
        recipe,
        &config,
        Path::new("."),
        log,
        None,
    )
    .unwrap()
}

#[test]
fn the_review_counts_only_different_values_in_a_row_as_ambiguous() {
    let session = session_over(&["16GB / 16GB", "8GB", "16GB, 512GB"]);
    let stats = session
        .evaluate_pattern(StepKind::ExtractValue, r"(\d+)\s?GB")
        .unwrap();
    assert_eq!(stats.ambiguous_rows, 1);
    assert_eq!(stats.matched_rows, 2, "an ambiguous row gets no value");
    assert_eq!(stats.coverage, 2.0 / 3.0);
}

#[test]
fn a_range_set_in_the_review_reads_numbers_the_way_the_values_write_them() {
    let cases = [
        (
            ["15,6 Zoll", "13,3 Zoll", "17,3 Zoll", "14 Zoll"],
            DecimalMark::Comma,
        ),
        (
            ["15.6 Zoll", "13.3 Zoll", "17.3 Zoll", "14 Zoll"],
            DecimalMark::Point,
        ),
    ];
    for (values, mark) in cases {
        let mut session = session_over(&values);
        let suggested = session.suggested_range().unwrap().unwrap();
        assert_eq!(suggested.decimal_mark, Some(mark));
        assert_eq!((suggested.min, suggested.max), (13.3, 17.3));
        session
            .set_range(Some(ValueRange::between(13.0, 16.0)))
            .unwrap();
        let Step::ExtractValue(extraction) = session.current().unwrap().step() else {
            panic!("the first proposal extracts a value");
        };
        assert_eq!(extraction.range.unwrap().decimal_mark, Some(mark));
    }
}

#[test]
fn rows_a_column_check_pinned_are_shown_once_but_not_counted() {
    let mut values = vec!["ohne".to_string(); 19];
    values.push("16GB".to_string());
    let pinned = [19, 19, 0];
    let sample = ColumnSample::evenly_spaced_including(SOURCE_COLUMN, values, 5, &pinned);
    assert_eq!(sample.cells(), ["ohne", "ohne", "ohne", "16GB"]);
    assert_eq!(sample.counted_rows(), 3);

    let text = format!("{SOURCE_COLUMN}\nohne\n");
    let source = CsvSource::from_bytes(
        "pinned.csv",
        text.as_bytes(),
        SEMICOLON,
        &ReadingSettings::default(),
    )
    .unwrap();
    let recipe = Recipe::new(
        "pinned",
        InputSettings::new(SOURCE_COLUMN, None, source.dialect()),
    );
    let config = ProjectConfig::named("demo");
    let log = DecisionLog::discarding(&config.log, &recipe.id);
    let session = ReviewSession::start(
        &sample,
        SessionInput::describe(&source, 20),
        recipe,
        &config,
        Path::new("."),
        log,
        None,
    )
    .unwrap();
    let stats = session
        .evaluate_pattern(StepKind::ExtractValue, r"(\d+)GB")
        .unwrap();
    assert_eq!(stats.matched_rows, 0);
    assert_eq!(stats.coverage, 0.0);
    let preview = session.preview(10, PreviewRows::All).unwrap();
    assert!(preview.rows.iter().any(|row| row.original == "16GB"));
}

#[test]
fn a_pattern_that_takes_the_text_of_an_accepted_column_says_so() {
    let mut session = session_over(&["16GB", "ohne", "8 GB", "32GB"]);
    session
        .add_manual(StepKind::ExtractValue, "RAM", r"(\d+)\s?GB")
        .unwrap();
    let stats = session
        .evaluate_pattern(StepKind::ExtractValue, r"(\d+\s?GB)")
        .unwrap();
    assert_eq!(stats.shared_claims.len(), 1);
    assert_eq!(stats.shared_claims[0].column, "RAM");
    assert_eq!(stats.shared_claims[0].rows, 3);
    let separate = session
        .evaluate_pattern(StepKind::ExtractValue, "ohne")
        .unwrap();
    assert!(separate.shared_claims.is_empty());
}

#[test]
fn the_review_measures_a_step_as_apply_writes_it() {
    let cells = [
        "24 - 12 oz bottles",
        "18 - 500 g pkgs.",
        "1 kg pkg.",
        "12 - 355 ml cans",
        "10 boxes",
    ];
    let mut session = session_over(&cells);
    session
        .add_manual(StepKind::ExtractValue, "Unit", r"\d+\s?(oz|g|kg|ml)")
        .unwrap();
    let stats = session
        .evaluate_pattern(StepKind::ExtractValue, r"(\d+)")
        .unwrap();
    session
        .add_manual(StepKind::ExtractValue, "Quantity", r"(\d+)")
        .unwrap();
    let recipe = session.finish().unwrap();
    let compiled = CompiledRecipe::new(&recipe, Path::new(".")).unwrap();
    let quantity = recipe
        .output_columns()
        .iter()
        .position(|name| *name == "Quantity")
        .unwrap();
    let rows = cells.map(|cell| compiled.split(cell));
    let written = rows
        .iter()
        .filter(|row| row.fields[quantity].status.has_value())
        .count();
    assert_eq!(stats.matched_rows, written);
    assert_eq!(stats.coverage, written as f64 / cells.len() as f64);
    assert!(rows[0].fields[quantity].is_ambiguous());
    assert!(
        rows[0].residual.text().contains("24"),
        "the text of an ambiguous match stays in the residual"
    );
}

/// What the review showed for a step when it was accepted.
struct Promise {
    column: String,
    coverage: f64,
}

fn accept_promising(session: &mut ReviewSession, display: &str, name: &str) -> Promise {
    advance_to(session, display);
    let coverage = session.current().unwrap().stats().coverage;
    session.accept(name).unwrap();
    Promise {
        column: name.to_string(),
        coverage,
    }
}

/// The characters of a cell that no step takes and that are not separators, without spaces.
fn untaken_text(cell: &str, compiled: &CompiledRecipe) -> String {
    let covered = compiled.covered_spans(cell);
    cell.char_indices()
        .filter(|(index, _)| !covered.iter().any(|span| span.contains(index)))
        .filter(|(index, _)| !compiled.tokenizer().is_separator_at(cell, *index))
        .map(|(_, character)| character)
        .filter(|character| !character.is_whitespace())
        .collect()
}

fn without_spaces(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_whitespace())
        .collect()
}

fn assert_apply_writes_what_the_review_showed(
    input: &DemoInput,
    mut session: ReviewSession,
    promises: &[Promise],
) {
    assert_eq!(
        input.sample.len(),
        input.rows,
        "the sample is the whole file"
    );
    while session.current().is_some() {
        session.hard_decline().unwrap();
    }
    let preview = session.preview(input.rows, PreviewRows::All).unwrap();
    let whole_column = session.whole_column().unwrap();
    let recipe = session.finish().unwrap();
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let options = ApplyOptions {
        status_column: false,
        byte_order_mark: false,
        drift_tolerance: 0.0,
    };
    let mut written = Vec::new();
    let report = ApplyJob::new(&recipe, &compiled, &input.source)
        .unwrap()
        .run(&mut written, &options)
        .unwrap()
        .into_single()
        .unwrap();

    for promise in promises {
        let step = report
            .steps
            .iter()
            .find(|step| step.column == promise.column)
            .unwrap();
        assert_eq!(
            step.coverage, promise.coverage,
            "coverage of {}",
            promise.column
        );
    }

    let output = CsvSource::from_bytes(
        "output.csv",
        written,
        SEMICOLON,
        &ReadingSettings::default(),
    )
    .unwrap();
    let originals = output.column_values(SOURCE_COLUMN).unwrap();
    let residuals = output.column_values(&preview.residual_column).unwrap();
    let columns: Vec<Vec<String>> = preview
        .columns
        .iter()
        .map(|column| output.column_values(column).unwrap())
        .collect();
    assert_eq!(preview.rows.len(), originals.len());
    assert_eq!(whole_column.rows(), originals.len());
    for (row, original) in originals.iter().enumerate() {
        let shown = whole_column.row(row);
        assert_eq!(shown.original, *original);
        for (column, value) in columns.iter().zip(&shown.values) {
            assert_eq!(column[row], value.value, "a value of row {row}");
        }
        assert_eq!(residuals[row], shown.residual, "the residual of row {row}");
    }
    for shown in &preview.rows {
        let at = originals
            .iter()
            .position(|original| *original == shown.original)
            .unwrap();
        for (column, value) in columns.iter().zip(&shown.values) {
            assert_eq!(column[at], value.value, "a value of '{}'", shown.original);
        }
        assert_eq!(
            residuals[at], shown.residual,
            "the residual of '{}'",
            shown.original
        );
    }

    for (original, residual) in originals.iter().zip(&residuals) {
        assert_eq!(
            without_spaces(residual),
            untaken_text(original, &compiled),
            "every character of '{original}' is in a column, the residual or a separator"
        );
    }
}

#[test]
fn the_processor_review_promises_what_apply_writes() {
    let input = DemoInput::load(PROCESSORS);
    let mut session = input.review(input.new_recipe());
    let promises = [
        ("Intel | AMD", "Hersteller"),
        ("[number] C", "Kerne"),
        ("[number] T", "Threads"),
        ("[number] GHz", "Takt_GHz"),
        ("boxed | tray", "Verpackung"),
    ]
    .map(|(display, name)| accept_promising(&mut session, display, name));
    assert_apply_writes_what_the_review_showed(&input, session, &promises);
}

#[test]
fn the_notebook_review_with_ranges_and_ignores_promises_what_apply_writes() {
    let input = DemoInput::load(NOTEBOOKS);
    let mut session = input.review(input.new_recipe());
    let mut promises = vec![
        accept_promising(&mut session, "Dell | HP | Lenovo", "Hersteller"),
        accept_promising(&mut session, "[letters][number]-[number][letters]", "CPU"),
    ];
    for (name, min, max) in [("RAM_GB", 2.0, 128.0), ("SSD_GB", 129.0, 8192.0)] {
        advance_to(&mut session, "[number] GB");
        session
            .set_range(Some(ValueRange::between(min, max)))
            .unwrap();
        session.set_missing_value(GOLD_MISSING_VALUE).unwrap();
        promises.push(accept_promising(&mut session, "[number] GB", name));
    }
    for leftover in ["RAM", "SSD"] {
        advance_to(&mut session, leftover);
        session.ignore().unwrap();
    }
    assert_apply_writes_what_the_review_showed(&input, session, &promises);
}

#[test]
fn the_whole_column_counts_what_the_preview_of_every_row_selects() {
    let input = DemoInput::load(NOTEBOOKS);
    let mut session = input.review(input.new_recipe());
    advance_to(&mut session, "[number] GB");
    let whole_column = session.whole_column().unwrap();
    let outcomes = whole_column.outcomes(|| true).expect("a rule is open");
    for filter in [
        PreviewRows::WithoutMatch,
        PreviewRows::NeedingAttention,
        PreviewRows::Corrected,
    ] {
        let previewed = session.preview(input.rows, filter).unwrap();
        let counted = outcomes.rows_of(filter).unwrap();
        let originals: Vec<String> = counted
            .iter()
            .map(|&row| whole_column.row(row).original)
            .collect();
        let shown: Vec<String> = previewed.rows.into_iter().map(|row| row.original).collect();
        assert_eq!(originals, shown, "{filter:?}");
    }
    assert!(outcomes.rows_of(PreviewRows::All).is_none());

    let valued_rows: usize = outcomes.values().iter().map(|value| value.rows.len()).sum();
    let rows_with_a_value = (0..whole_column.rows())
        .filter_map(|row| whole_column.row(row).proposed)
        .filter(|field| field.status.has_value() && !field.value.is_empty())
        .count();
    assert_eq!(valued_rows, rows_with_a_value);
    let counts: Vec<usize> = outcomes
        .values()
        .iter()
        .map(|value| value.rows.len())
        .collect();
    assert!(counts.is_sorted_by(|more, fewer| more >= fewer));
}

#[test]
fn a_count_of_the_whole_column_stops_when_no_longer_wanted() {
    fn shared_with_a_thread<T: Send + Sync>(_: &T) {}
    let input = DemoInput::load(PROCESSORS);
    let session = input.review(input.new_recipe());
    let whole_column = session.whole_column().unwrap();
    shared_with_a_thread(&whole_column);
    assert!(whole_column.has_rule());
    assert!(whole_column.outcomes(|| false).is_none());
}

#[test]
fn switching_the_type_and_back_keeps_the_value_settings() {
    let mut session = session_over(&["16GB", "8 GB", "32GB oder 64GB", "ohne"]);
    session.start_manual_rule(StepKind::ExtractValue).unwrap();
    session.edit_pattern(r"(\d+)GB").unwrap();
    session.set_on_multiple(OnMultiple::First).unwrap();
    session.set_missing_value("keiner").unwrap();

    session.set_kind(StepKind::ExtractFlag).unwrap();
    assert_eq!(session.current().unwrap().kind(), StepKind::ExtractFlag);
    assert!(session.set_on_multiple(OnMultiple::LeaveEmpty).is_err());
    session.edit_pattern(r"(\d+)\s?GB").unwrap();
    session.set_kind(StepKind::Ignore).unwrap();
    session.set_kind(StepKind::ExtractValue).unwrap();

    let draft = session.current().unwrap();
    let Step::ExtractValue(extraction) = draft.step() else {
        panic!("the draft is a value rule again");
    };
    assert_eq!(extraction.on_multiple, OnMultiple::First);
    assert_eq!(extraction.missing_value, "keiner");
    assert_eq!(extraction.rule.pattern.as_deref(), Some(r"(\d+)\s?GB"));
    assert_eq!(draft.stats().matched_rows, 3);
}

#[test]
fn an_own_rule_refined_in_the_review_is_the_rule_written_by_hand() {
    let mut session = session_over(&["16GB", "8 GB", "ohne", "32GB"]);
    session.start_manual_rule(StepKind::ExtractFlag).unwrap();
    assert!(session.current().unwrap().is_blank());
    assert!(!session.whole_column().unwrap().has_rule());
    assert!(session.accept("RAM").is_err(), "a rule needs a pattern");
    assert!(session.skip().is_err(), "only proposals are skipped");
    session.edit_pattern(r"(\d+)GB").unwrap();
    session.set_kind(StepKind::ExtractValue).unwrap();
    session.edit_pattern(r"(\d+)\s?GB").unwrap();
    let id = session.accept("RAM").unwrap();

    let written = &session.recipe().steps[&id];
    let missing_value = &ProjectConfig::named("demo").proposals.missing_value;
    let mut by_hand = Step::with_rule(
        StepKind::ExtractValue,
        "RAM",
        SOURCE_COLUMN,
        RuleDefinition::pattern(r"(\d+)\s?GB"),
    )
    .with_missing_value(missing_value);
    *by_hand.provenance_mut() = written.provenance().clone();
    assert_eq!(written, &by_hand);
    let origin = written.provenance().origin.as_ref().unwrap();
    assert_eq!(origin.proposer, Origin::MANUAL_PROPOSER);
}

#[test]
fn an_accepted_step_is_changed_in_its_place_and_the_change_can_be_undone() {
    let mut session = session_over(&["16GB 512GB SSD", "8 GB 256GB SSD", "ohne", "32GB 1TB"]);
    let ram = session
        .add_manual(StepKind::ExtractValue, "RAM", r"(\d+)\s?GB")
        .unwrap();
    session
        .add_manual(StepKind::ExtractFlag, "SSD", "SSD")
        .unwrap();
    let before = session.recipe().clone();

    session.edit_step(&ram).unwrap();
    let draft = session.current().unwrap();
    assert_eq!(draft.edited_step(), Some(&ram));
    assert!(!draft.is_edited());
    assert!(
        draft.stats().shared_claims.is_empty(),
        "the step is measured beside the recipe, not against itself"
    );
    assert!(session.accept("SSD").is_err(), "another step's column");
    session.edit_pattern(r"^(\d+)\s?GB").unwrap();
    assert_eq!(session.accept("RAM").unwrap(), ram);

    let changed = session.recipe();
    assert_eq!(changed.order, before.order);
    assert_eq!(
        changed.steps[&ram].rule().pattern.as_deref(),
        Some(r"^(\d+)\s?GB")
    );
    assert_eq!(
        changed.steps[&ram].provenance().origin,
        before.steps[&ram].provenance().origin
    );
    session.undo().unwrap();
    assert_eq!(session.recipe().steps, before.steps);
}

#[test]
fn closing_a_changed_step_unchanged_leaves_the_recipe_as_it_was() {
    let mut session = session_over(&["16GB", "8 GB", "ohne", "32GB"]);
    let ram = session
        .add_manual(StepKind::ExtractValue, "RAM", r"(\d+)\s?GB")
        .unwrap();
    let columns = |session: &ReviewSession| session.preview(4, PreviewRows::All).unwrap().columns;
    session.edit_step(&ram).unwrap();
    assert!(
        columns(&session).is_empty(),
        "the changed step is the open rule"
    );
    session.edit_pattern("ohne").unwrap();
    session.close_rule().unwrap();
    assert_eq!(columns(&session), ["RAM"]);
    assert_eq!(
        session.recipe().steps[&ram].rule().pattern.as_deref(),
        Some(r"(\d+)\s?GB")
    );
}
