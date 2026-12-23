mod support;

use splitter_core::project::{LogSettings, ValuePrivacy};
use splitter_core::{
    Answer, ColumnProfile, ColumnSample, ColumnSuffixes, DecisionLog, Finding, InputSettings,
    PartKind, Preparation, ProjectConfig, Recipe, ReviewSession, RowContext, Rule, SessionInput,
    StepKind, SuggestedAction, SuggestedStep, Suggestion, Suggestions, TextEncoding,
};
use splitter_core::{ContentHash, CsvDialect, CsvSource, FileColumns, ReadingSettings};
use std::path::Path;
use support::generated::{Generated, ROWS, Seeded};

const COLUMN: &str = "Spalte";
const DELIMITER: char = ';';
const RARE_ROWS: [usize; 2] = [600, 610];

fn profile(values: Vec<String>) -> ColumnProfile {
    ColumnProfile::of(COLUMN, values, DELIMITER)
}

fn suggestion(rule: Rule, values: Vec<String>, context: &RowContext) -> Option<Suggestion> {
    rule.find(&profile(values), context)
}

fn found(rule: Rule, values: Vec<String>) -> Suggestion {
    suggestion(rule, values, &RowContext::default()).expect("the rule fires")
}

fn prices_with_a_rare_note() -> Vec<String> {
    let mut values = Generated::prices(7);
    for row in RARE_ROWS {
        values[row] = "ca. 12 €".to_string();
    }
    values
}

fn descriptions_with_ids(seed: u64) -> (Vec<String>, Vec<String>) {
    let mut random = Seeded(seed);
    let ids = Generated::ids(seed);
    let descriptions = ids
        .iter()
        .map(|id| format!("Teil {id} {}", random.pick(&["rot", "blau", "grün"])))
        .collect();
    (descriptions, ids)
}

fn matches(pattern: &str, text: &str) -> bool {
    regex::Regex::new(pattern).unwrap().is_match(text)
}

fn added_step(suggestion: &Suggestion) -> SuggestedStep {
    match suggestion.action(COLUMN, &ColumnSuffixes::default()) {
        SuggestedAction::AddStep(step) => step,
        SuggestedAction::Prepare(rules) => panic!("a step is expected, not {rules:?}"),
    }
}

/// The column's values after a click on the suggestion changed how the file is read.
fn prepared(suggestion: &Suggestion, values: &[String]) -> Vec<String> {
    let SuggestedAction::Prepare(rules) = suggestion.action(COLUMN, &ColumnSuffixes::default())
    else {
        panic!("a preparation rule is expected");
    };
    for rule in &rules {
        assert_eq!(Rule::behind(&rule.op), Some(suggestion.rule));
    }
    let columns = [COLUMN.to_string()];
    let preparation = Preparation::for_columns(&rules, &columns).unwrap();
    values
        .iter()
        .map(|value| preparation.prepare(0, value.clone(), |_| {}))
        .collect()
}

#[test]
fn rare_shapes_get_a_note_column() {
    let suggestion = found(Rule::RareShapes, prices_with_a_rare_note());
    assert_eq!(suggestion.rows, RARE_ROWS);
    assert_eq!(suggestion.examples, ["ca. 12 €"]);
    let step = added_step(&suggestion);
    assert_eq!(step.kind, StepKind::ExtractValue);
    assert_eq!(step.column, "Spalte Note");
    assert!(matches(&step.pattern, "ca. 12 €"));
    assert!(!matches(&step.pattern, "12,50 €"));
}

#[test]
fn a_click_empties_zeros_and_placeholders_and_changes_no_other_cell() {
    let values = Generated::prices(7);
    for (rule, rows) in [
        (Rule::ZeroAmounts, &Generated::ZERO_ROWS[..]),
        (Rule::Placeholders, &Generated::PLACEHOLDER_ROWS[..]),
    ] {
        let suggestion = found(rule, values.clone());
        assert_eq!(suggestion.rows, rows);
        let after = prepared(&suggestion, &values);
        for (row, value) in values.iter().enumerate() {
            let expected = if rows.contains(&row) { "" } else { value };
            assert_eq!(after[row], expected, "row {row} after {rule:?}");
        }
        assert!(is_settled(rule, after));
    }
}

/// Whether the rule finds nothing any more.
fn is_settled(rule: Rule, values: Vec<String>) -> bool {
    suggestion(rule, values, &RowContext::default()).is_none()
}

#[test]
fn placeholders_are_no_rare_shape() {
    assert!(is_settled(Rule::RareShapes, Generated::prices(7)));
}

#[test]
fn a_column_of_several_parts_is_there_to_be_split_but_gets_no_suggestion_for_it() {
    let packed = profile(Generated::mixed_text(11));
    assert_eq!(packed.packed_part(), Some(PartKind::NumberWithSuffix));
    assert_eq!(profile(Generated::prices(7)).packed_part(), None);
    for (name, values) in clean_columns() {
        assert_eq!(profile(values).packed_part(), None, "column {name}");
    }
}

#[test]
fn a_click_unifies_the_spelling_of_whole_words_only() {
    let mut values = Generated::mixed_text(11);
    let suggestion = found(Rule::SpellingVariants, values.clone());
    assert_eq!(suggestion.rows, [Generated::VARIANT_ROW]);
    values.push("Gehausedeckel".to_string());
    let after = prepared(&suggestion, &values);
    assert!(after[Generated::VARIANT_ROW].contains("Gehäuse"));
    assert_eq!(after.last().unwrap(), "Gehausedeckel");
    let changed = values.iter().zip(&after).filter(|(old, new)| old != new);
    assert_eq!(changed.count(), 1);
}

#[test]
fn a_click_cleans_extra_whitespace() {
    let values = Generated::mixed_text(11);
    let suggestion = found(Rule::ExtraWhitespace, values.clone());
    assert_eq!(suggestion.rows, Generated::DOUBLE_SPACE_ROWS);
    assert!(is_settled(
        Rule::ExtraWhitespace,
        prepared(&suggestion, &values)
    ));
}

#[test]
fn a_bracketed_tail_gets_its_own_column() {
    let suggestion = found(Rule::BracketedTail, Generated::mixed_text(11));
    assert_eq!(suggestion.rows, Generated::BRACKET_ROWS);
    let step = added_step(&suggestion);
    assert_eq!(step.column, "Spalte Brackets");
    assert!(matches(&step.pattern, "Rahmen rot, 45mm (Muster)"));
}

#[test]
fn a_token_equal_to_another_column_is_left_out_of_the_leftover_by_its_kind() {
    let (descriptions, ids) = descriptions_with_ids(3);
    let context = RowContext::new([("Nummer".to_string(), ids)]);
    let suggestion =
        suggestion(Rule::SameAsOtherColumn, descriptions, &context).expect("the rule fires");
    assert_eq!(suggestion.rows.len(), ROWS);
    let Finding::SameAsOtherColumn { other, kind, .. } = &suggestion.finding else {
        panic!("a same-as finding");
    };
    assert_eq!(other, "Nummer");
    assert_eq!(*kind, PartKind::Number { digits: 7 });
    let step = added_step(&suggestion);
    assert_eq!(step.kind, StepKind::Ignore);
    assert!(matches(&step.pattern, "Teil 7654321 rot"));
    assert!(!matches(&step.pattern, "Teil 765432 rot"));
}

fn clean_columns() -> Vec<(&'static str, Vec<String>)> {
    let mut random = Seeded(19);
    let quantities = (0..ROWS)
        .map(|_| (1 + random.below(20)).to_string())
        .collect();
    let prices = (0..ROWS)
        .map(|_| format!("{},{:02} €", 1 + random.below(500), random.below(100)))
        .collect();
    let colours = (0..ROWS)
        .map(|_| random.pick(&["rot", "blau", "grün", "schwarz"]).to_string())
        .collect();
    let codes = (0..ROWS)
        .map(|_| format!("AB-{}", 1_000 + random.below(9_000)))
        .collect();
    let names = (0..ROWS)
        .map(|_| {
            let first = random.pick(&["Gehäuse", "Rahmen", "Platte"]);
            format!("{first} {}", random.pick(&["groß", "klein"]))
        })
        .collect();
    vec![
        ("Nummer", Generated::ids(3)),
        ("Datum", Generated::dates(5)),
        ("Menge", quantities),
        ("Preis", prices),
        ("Farbe", colours),
        ("Code", codes),
        ("Name", names),
    ]
}

#[test]
fn clean_columns_get_no_suggestions() {
    let columns = clean_columns();
    for (name, values) in &columns {
        let others = columns
            .iter()
            .filter(|(other, _)| other != name)
            .map(|(other, values)| (other.to_string(), values.clone()));
        let suggestions = Suggestions::for_column(
            &ColumnProfile::of(*name, values.clone(), DELIMITER),
            &RowContext::new(others),
        );
        let rules: Vec<Rule> = suggestions.all().iter().map(|found| found.rule).collect();
        assert!(rules.is_empty(), "column {name} got {rules:?}");
    }
}

#[test]
fn suggestions_come_strongest_first_and_few_are_shown() {
    let suggestions =
        Suggestions::for_column(&profile(Generated::mixed_text(11)), &RowContext::default());
    let strengths: Vec<f64> = suggestions
        .all()
        .iter()
        .map(|found| found.strength)
        .collect();
    assert!(strengths.windows(2).all(|pair| pair[0] >= pair[1]));
    assert!(suggestions.shown().len() <= Suggestions::SHOWN);
    assert_eq!(
        suggestions.shown().len() + suggestions.hidden(),
        suggestions.all().len()
    );
}

fn review(values: &[String], preferred_part: Option<PartKind>) -> ReviewSession {
    let config = ProjectConfig::named("profile");
    let dialect = CsvDialect {
        delimiter: DELIMITER as u8,
        encoding: TextEncoding::Utf8,
    };
    let recipe = Recipe::new("profile", InputSettings::new(COLUMN, None, dialect));
    let log = DecisionLog::discarding(&config.log, &recipe.id);
    let sample = ColumnSample::evenly_spaced(COLUMN, values.to_vec(), config.proposals.sample_size);
    let input = SessionInput {
        file_name: "generated.csv".to_string(),
        sha256: ContentHash::of(b"generated"),
        rows: values.len(),
        headers: vec![COLUMN.to_string()],
    };
    ReviewSession::start(
        &sample,
        input,
        recipe,
        &config,
        Path::new("."),
        log,
        preferred_part,
    )
    .expect("session starts")
}

#[test]
fn a_step_added_from_a_suggestion_is_found_in_the_recipe_and_can_be_removed() {
    let values = prices_with_a_rare_note();
    let step = added_step(&found(Rule::RareShapes, values.clone()));
    let mut session = review(&values, None);
    assert_eq!(step.added_to(session.recipe()), None);
    session
        .add_manual(step.kind, &step.column, &step.pattern)
        .unwrap();
    let added = step.added_to(session.recipe()).unwrap().clone();
    session.remove_step(&added).unwrap();
    assert_eq!(step.added_to(session.recipe()), None);
}

#[test]
fn proposals_for_the_preferred_part_come_first() {
    let values = Generated::mixed_text(11);
    let preferred = Some(PartKind::NumberWithSuffix);
    let session = review(&values, preferred);
    let first = session.current().unwrap().proposal().unwrap();
    assert_eq!(first.part_kind(session.sample().cells()), preferred);
}

#[test]
fn a_file_read_once_checks_each_column_against_the_others() {
    let (descriptions, ids) = descriptions_with_ids(3);
    let mut text = String::from("Nummer;Bezeichnung\n");
    for (id, description) in ids.iter().zip(&descriptions) {
        text.push_str(&format!("{id};{description}\n"));
    }
    let source = CsvSource::from_bytes(
        "teile.csv",
        text.as_bytes(),
        DELIMITER as u8,
        &ReadingSettings::default(),
    )
    .expect("valid csv");
    let columns = FileColumns::read(&source).expect("readable");
    assert_eq!(
        columns.names().collect::<Vec<_>>(),
        ["Nummer", "Bezeichnung"]
    );
    let check = columns.check("Bezeichnung").expect("a column of the file");
    assert_eq!(check.profile.rows(), ROWS);
    let rules: Vec<Rule> = check
        .suggestions
        .all()
        .iter()
        .map(|found| found.rule)
        .collect();
    assert!(rules.contains(&Rule::SameAsOtherColumn));
    assert!(columns.check("Gewicht").is_none());
}

#[test]
fn answers_to_suggestions_are_logged_with_values_as_the_privacy_setting_allows() {
    let values = prices_with_a_rare_note();
    let note = found(Rule::RareShapes, values.clone());
    let input = SessionInput {
        file_name: "preise.csv".to_string(),
        sha256: ContentHash::of(b"preise"),
        rows: values.len(),
        headers: vec![COLUMN.to_string()],
    };
    let logged = |privacy: ValuePrivacy| -> serde_json::Value {
        let directory = tempfile::tempdir().unwrap();
        let settings = LogSettings {
            values: privacy,
            ..LogSettings::default()
        };
        let mut log = DecisionLog::of_checks(directory.path(), &settings).unwrap();
        log.suggestion_answered(&input, COLUMN, &note, Answer::Change)
            .unwrap();
        let text = std::fs::read_to_string(log.path().unwrap()).unwrap();
        serde_json::from_str(text.lines().next().unwrap()).unwrap()
    };

    let full = logged(ValuePrivacy::Full);
    assert_eq!(full["event"], "suggestion_answered");
    assert_eq!(full["rule"], "rare_shapes");
    assert_eq!(full["answer"], "change");
    assert_eq!(full["rows"], RARE_ROWS.len());
    assert_eq!(full["examples"][0], "ca. 12 €");
    let hashed = logged(ValuePrivacy::Hashed);
    assert_eq!(
        hashed["examples"][0],
        ContentHash::of("ca. 12 €".as_bytes()).as_str()
    );
    assert!(logged(ValuePrivacy::None).get("examples").is_none());
}
