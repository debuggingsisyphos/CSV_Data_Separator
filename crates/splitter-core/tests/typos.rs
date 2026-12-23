mod support;

use splitter_core::{
    ApplyJob, ApplyOptions, ApplyReport, ColumnSample, CsvSource, DecisionLog, FieldStatus,
    InputSettings, PreviewRows, ProjectConfig, ProposalKind, ReadingSettings, Recipe,
    ReviewSession, RuleDefinition, SessionInput, Step, TypoTolerance, ValueExtraction,
};
use std::path::Path;
use support::SEMICOLON;

const COLUMN: &str = "Bezeichnung";
const BRANDS: [&str; 4] = ["Lenovo", "Fujitsu", "Medion", "Toshiba"];
const ROWS: usize = 200;
const MISSPELLED_ROWS: [(usize, &str); 3] = [(7, "Lenvo"), (51, "Lenvo"), (93, "Fujitsy")];

fn source(text: &str) -> CsvSource {
    CsvSource::from_bytes(
        "test.csv",
        text.as_bytes(),
        SEMICOLON,
        &ReadingSettings::default(),
    )
    .unwrap()
}

fn brand_list() -> CsvSource {
    let mut text = format!("{COLUMN}\n");
    for row in 0..ROWS {
        let brand = MISSPELLED_ROWS
            .iter()
            .find(|(misspelled, _)| *misspelled == row)
            .map_or(BRANDS[row % BRANDS.len()], |(_, written)| written);
        text.push_str(&format!("{brand} Laptop {}GB\n", 8 << (row % 3)));
    }
    source(&text)
}

fn brand_recipe(rule: RuleDefinition) -> Recipe {
    let mut recipe = Recipe::new(
        "brands",
        InputSettings::new(COLUMN, None, brand_list().dialect()),
    );
    recipe.add_step(Step::ExtractValue(ValueExtraction::new(
        "Marke", COLUMN, rule,
    )));
    recipe
}

fn first_rule(recipe: &Recipe) -> &RuleDefinition {
    recipe.steps.values().next().expect("one step").rule()
}

fn brands() -> Vec<String> {
    BRANDS.iter().map(|brand| brand.to_string()).collect()
}

fn apply(recipe: &Recipe, input: &CsvSource) -> (String, ApplyReport) {
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let mut output = Vec::new();
    let options = ApplyOptions {
        status_column: true,
        byte_order_mark: false,
        drift_tolerance: 0.05,
    };
    let report = ApplyJob::new(recipe, &compiled, input)
        .unwrap()
        .run(&mut output, &options)
        .unwrap()
        .into_single()
        .unwrap();
    (String::from_utf8(output).unwrap(), report)
}

fn brand_review() -> ReviewSession {
    let input = brand_list();
    let values = input.column_values(COLUMN).unwrap();
    let rows = values.len();
    let config = ProjectConfig::named("typos");
    let sample = ColumnSample::evenly_spaced(COLUMN, values, config.proposals.sample_size);
    let recipe = Recipe::new("brands", InputSettings::new(COLUMN, None, input.dialect()));
    let log = DecisionLog::discarding(&config.log, &recipe.id);
    let mut session = ReviewSession::start(
        &sample,
        SessionInput::describe(&input, rows),
        recipe,
        &config,
        Path::new("."),
        log,
        None,
    )
    .unwrap();
    let brand_proposal = session
        .open_proposals()
        .find(|proposal| {
            proposal.candidate.kind == ProposalKind::Category
                && proposal.candidate.display.contains("Lenovo")
        })
        .expect("the brands are proposed as a category")
        .id
        .clone();
    session.focus(&brand_proposal).unwrap();
    session
}

#[test]
fn misspelled_values_are_corrected_and_marked_in_every_apply() {
    let recipe = brand_recipe(RuleDefinition::typo_tolerant_vocabulary(brands()));
    let (output, report) = apply(&recipe, &brand_list());
    assert!(output.contains("Lenvo Laptop 16GB;Lenovo;"));
    assert!(
        output.contains("Lenvo Laptop 16GB;Lenovo;Laptop 16GB;Marke:corrected"),
        "{output}"
    );
    let step = &report.steps[0];
    assert_eq!(
        step.rows_with(FieldStatus::Corrected),
        MISSPELLED_ROWS.len()
    );
    assert_eq!(step.coverage, 1.0);
    assert!(!step.statuses[&FieldStatus::Corrected].examples.is_empty());
    assert!(!report.has_warnings(), "corrections are no warnings");
}

#[test]
fn recipes_without_typo_tolerance_keep_their_output() {
    let recipe = brand_recipe(RuleDefinition::vocabulary(brands()));
    let (_, report) = apply(&recipe, &brand_list());
    assert_eq!(report.steps[0].rows_with(FieldStatus::Corrected), 0);
    assert_eq!(
        report.steps[0].rows_with(FieldStatus::NotMentioned),
        MISSPELLED_ROWS.len()
    );
}

#[test]
fn aliases_match_exactly_and_words_declared_no_typo_stay_unmatched() {
    let mut rule = RuleDefinition::typo_tolerant_vocabulary(brands());
    rule.aliases
        .insert("Lenvo".to_string(), "Lenovo".to_string());
    rule.not_typo.push("Fujitsy".to_string());
    let recipe = brand_recipe(rule);
    let (output, report) = apply(&recipe, &brand_list());
    assert!(output.contains("Lenvo Laptop 16GB;Lenovo;"));
    let step = &report.steps[0];
    assert_eq!(step.rows_with(FieldStatus::Corrected), 0);
    assert_eq!(step.rows_with(FieldStatus::NotMentioned), 1);
}

#[test]
fn typo_settings_are_kept_in_the_recipe_file() {
    let mut rule = RuleDefinition::typo_tolerant_vocabulary(brands());
    rule.aliases
        .insert("Lenvo".to_string(), "Lenovo".to_string());
    rule.not_typo.push("Fujitsy".to_string());
    let recipe = brand_recipe(rule.clone());
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("brands.toml");
    recipe.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#"typos = "auto""#), "{text}");
    assert!(text.contains(r#"aliases = { Lenvo = "Lenovo" }"#), "{text}");
    let loaded = Recipe::load(&path).unwrap();
    assert_eq!(first_rule(&loaded), &rule);
    let untouched = brand_recipe(RuleDefinition::vocabulary(brands()));
    untouched.save(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        !text.contains("typos"),
        "old recipes stay as they were: {text}"
    );
    assert_eq!(
        first_rule(&Recipe::load(&path).unwrap()).typos,
        TypoTolerance::Off
    );
}

#[test]
fn the_category_proposal_folds_misspellings_and_lists_them_as_corrections() {
    let session = brand_review();
    let draft = session.current().unwrap();
    let values = draft.step().rule().values.clone().unwrap();
    assert!(
        !values
            .iter()
            .any(|value| value == "Lenvo" || value == "Fujitsy")
    );
    assert_eq!(draft.stats().corrected_rows, MISSPELLED_ROWS.len());
    let corrections = session.corrections().unwrap();
    let listed: Vec<(&str, &str, usize, bool)> = corrections
        .iter()
        .map(|entry| {
            let correction = &entry.correction;
            (
                correction.written.as_str(),
                correction.value.as_str(),
                correction.rows,
                entry.kept,
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("Lenvo", "Lenovo", 2, true),
            ("Fujitsy", "Fujitsu", 1, true)
        ]
    );
    let preview = session.preview(ROWS, PreviewRows::Corrected).unwrap();
    assert_eq!(preview.rows.len(), MISSPELLED_ROWS.len());
}

#[test]
fn accepted_corrections_become_aliases_and_taken_back_ones_no_typos() {
    let mut session = brand_review();
    session.keep_corrections(&["Lenvo".to_string()]).unwrap();
    assert_eq!(session.current().unwrap().stats().corrected_rows, 2);
    assert!(!session.corrections().unwrap()[1].kept);
    session.accept("Marke").unwrap();
    let rule = first_rule(session.recipe()).clone();
    assert_eq!(rule.typos, TypoTolerance::Auto);
    assert_eq!(
        rule.aliases.get("Lenvo").map(String::as_str),
        Some("Lenovo")
    );
    assert_eq!(rule.not_typo, ["Fujitsy"]);
}

/// The regex of the open rule with a word replaced, as a person edits it.
fn regex_with(session: &ReviewSession, word: &str, replacement: &str) -> String {
    let rule = session.current().unwrap().step().rule();
    rule.effective_pattern().unwrap().replace(word, replacement)
}

#[test]
fn deleting_and_adding_words_in_the_regex_keeps_correcting_typos() {
    let mut session = brand_review();
    let edited = regex_with(&session, "Toshiba", "Siemens");
    assert!(!session.try_pattern(&edited).unwrap().stops_correcting_typos);
    session.edit_pattern(&edited).unwrap();
    let draft = session.current().unwrap();
    assert!(draft.step().rule().pattern.is_none());
    assert_eq!(draft.stats().corrected_rows, MISSPELLED_ROWS.len());
    let offered: Vec<(String, bool)> = session
        .vocabulary()
        .unwrap()
        .into_iter()
        .map(|entry| (entry.value, entry.kept))
        .collect();
    assert!(offered.contains(&("Toshiba".to_string(), false)));
    assert!(offered.contains(&("Siemens".to_string(), true)));
}

#[test]
fn deleting_a_word_in_the_regex_equals_unticking_it() {
    let mut ticked = brand_review();
    let kept: Vec<String> = brands()
        .into_iter()
        .filter(|brand| brand != "Medion")
        .collect();
    ticked.keep_values(&kept).unwrap();
    let mut edited = brand_review();
    let regex = regex_with(&edited, "Medion", "");
    edited.edit_pattern(&regex).unwrap();
    assert_eq!(
        edited.current().unwrap().step(),
        ticked.current().unwrap().step()
    );
}

#[test]
fn a_regex_beyond_a_list_of_words_says_that_typos_are_no_longer_corrected() {
    let mut session = brand_review();
    let list = regex_with(&session, "", "");
    let beyond = regex_with(&session, "Toshiba", "Toshiba\\d*");
    let tried = session.try_pattern(&beyond).unwrap();
    assert!(tried.stops_correcting_typos);
    session.edit_pattern(&beyond).unwrap();
    assert_eq!(session.current().unwrap().stats(), &tried.stats);
    assert_eq!(tried.stats.corrected_rows, 0);
    session.edit_pattern(&list).unwrap();
    assert!(session.current().unwrap().step().rule().tolerates_typos());
}
