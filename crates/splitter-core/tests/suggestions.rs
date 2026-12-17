mod support;

use splitter_core::project::{LogSettings, ValuePrivacy};
use splitter_core::suggestion::PreparedProposals;
use splitter_core::{
    Answer, ColumnProfile, ColumnSample, ColumnSuffixes, DecisionLog, Finding, InputSettings,
    PartKind, PreparedChange, PreparedStep, ProjectConfig, Recipe, ReviewSession, RowContext, Rule,
    SessionInput, Suggestion, Suggestions, TextEncoding,
};
use splitter_core::{Candidate, ContentHash, CsvDialect, ProposalKind, RuleDefinition};
use splitter_core::{CsvSource, DialectOverrides, FileColumns};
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

fn change(suggestion: &Suggestion) -> PreparedChange {
    let mut suggestion = suggestion.clone();
    suggestion.answer = Answer::Change;
    suggestion
        .prepared_step(COLUMN, &ColumnSuffixes::default())
        .expect("a change prepares a step")
        .change
}

#[test]
fn rare_shapes_move_to_a_note_column() {
    let suggestion = found(Rule::RareShapes, prices_with_a_rare_note());
    assert_eq!(suggestion.rows, RARE_ROWS);
    assert_eq!(suggestion.examples, ["ca. 12 €"]);
    assert_eq!(suggestion.answer, Answer::Change);
    let PreparedChange::Extract { pattern, column } = change(&suggestion) else {
        panic!("rare shapes extract a value");
    };
    assert_eq!(column, "Spalte Note");
    assert!(matches(&pattern, "ca. 12 €"));
    assert!(!matches(&pattern, "12,50 €"));
}

#[test]
fn zero_amounts_are_left_unless_changed() {
    let suggestion = found(Rule::ZeroAmounts, Generated::prices(7));
    assert_eq!(suggestion.rows, Generated::ZERO_ROWS);
    assert_eq!(suggestion.answer, Answer::Leave);
    assert_eq!(
        suggestion.prepared_step(COLUMN, &ColumnSuffixes::default()),
        None
    );
    let PreparedChange::Ignore { pattern } = change(&suggestion) else {
        panic!("zero amounts are ignored");
    };
    assert!(matches(&pattern, "0,00 €"));
    assert!(!matches(&pattern, "10,00 €"));
}

#[test]
fn placeholders_are_treated_as_empty() {
    let suggestion = found(Rule::Placeholders, Generated::prices(7));
    assert_eq!(suggestion.rows, Generated::PLACEHOLDER_ROWS);
    let PreparedChange::Ignore { pattern } = change(&suggestion) else {
        panic!("placeholders are ignored");
    };
    assert!(matches(&pattern, " k.A. "));
    assert!(!matches(&pattern, "k.A. 12"));
}

#[test]
fn placeholders_are_no_rare_shape() {
    assert!(
        suggestion(
            Rule::RareShapes,
            Generated::prices(7),
            &RowContext::default()
        )
        .is_none()
    );
}

#[test]
fn packed_parts_name_the_part_kind_found_in_most_rows() {
    let suggestion = found(Rule::PackedParts, Generated::mixed_text(11));
    assert_eq!(
        suggestion.finding,
        Finding::PackedParts {
            kind: PartKind::NumberWithSuffix
        }
    );
    assert_eq!(
        change(&suggestion),
        PreparedChange::PreferParts(PartKind::NumberWithSuffix)
    );
}

#[test]
fn spelling_variants_become_confirmed_spellings() {
    let suggestion = found(Rule::SpellingVariants, Generated::mixed_text(11));
    assert_eq!(suggestion.rows, [Generated::VARIANT_ROW]);
    let PreparedChange::Unify(aliases) = change(&suggestion) else {
        panic!("variants are unified");
    };
    assert_eq!(aliases["Gehause"], "Gehäuse");
}

#[test]
fn extra_whitespace_is_cleaned() {
    let suggestion = found(Rule::ExtraWhitespace, Generated::mixed_text(11));
    assert_eq!(suggestion.rows, Generated::DOUBLE_SPACE_ROWS);
    assert_eq!(change(&suggestion), PreparedChange::CleanSpaces);
}

#[test]
fn a_bracketed_tail_is_left_unless_changed() {
    let suggestion = found(Rule::BracketedTail, Generated::mixed_text(11));
    assert_eq!(suggestion.rows, Generated::BRACKET_ROWS);
    assert_eq!(suggestion.answer, Answer::Leave);
    let PreparedChange::Extract { pattern, column } = change(&suggestion) else {
        panic!("a bracketed tail is extracted");
    };
    assert_eq!(column, "Spalte Brackets");
    assert!(matches(&pattern, "Rahmen rot, 45mm (Muster)"));
}

#[test]
fn a_token_equal_to_another_column_is_removed_by_its_kind() {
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
    let PreparedChange::Ignore { pattern } = change(&suggestion) else {
        panic!("the copy is ignored");
    };
    assert!(matches(&pattern, "Teil 7654321 rot"));
    assert!(!matches(&pattern, "Teil 765432 rot"));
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
    assert!(suggestions.has_changes());
}

fn review(values: &[String], prepared: &[PreparedStep]) -> ReviewSession {
    let config = ProjectConfig::named("profile");
    let dialect = CsvDialect {
        delimiter: DELIMITER as u8,
        encoding: TextEncoding::Utf8,
    };
    let recipe = Recipe::new("profile", InputSettings::new(COLUMN, None, dialect));
    let log = DecisionLog::discarding(&config.log, &recipe.id);
    let wanted: Vec<usize> = prepared
        .iter()
        .flat_map(|step| step.rows.iter().copied())
        .collect();
    let sample = ColumnSample::evenly_spaced_including(
        COLUMN,
        values.to_vec(),
        config.proposals.sample_size,
        &wanted,
    );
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
        prepared,
    )
    .expect("session starts")
}

#[test]
fn prepared_steps_come_first_in_the_review() {
    let values = prices_with_a_rare_note();
    let suggestions = Suggestions::for_column(&profile(values.clone()), &RowContext::default());
    let prepared = suggestions.prepared_steps(COLUMN, &ColumnSuffixes::default());
    assert!(!prepared.is_empty());
    let session = review(&values, &prepared);
    let first = session.current().expect("a proposal is open").proposal();
    let step = session
        .prepared_step(&first.id)
        .expect("the first proposal comes from the column check");
    assert_eq!(first.candidate.proposer, step.rule.name());
    assert!(first.stats.matched_rows > 0);
}

#[test]
fn cleaning_spaces_is_set_on_the_recipe_and_the_sample() {
    let values = Generated::mixed_text(11);
    let prepared = [PreparedStep {
        rule: Rule::ExtraWhitespace,
        display: String::new(),
        change: PreparedChange::CleanSpaces,
        rows: Generated::DOUBLE_SPACE_ROWS.to_vec(),
    }];
    let session = review(&values, &prepared);
    assert!(session.recipe().input.clean_spaces);
    assert!(
        session
            .sample()
            .cells()
            .iter()
            .all(|cell| !cell.contains("  "))
    );
}

#[test]
fn confirmed_spellings_join_category_proposals_that_have_the_usual_value() {
    let aliases = [("Gehause".to_string(), "Gehäuse".to_string())].into();
    let prepared = PreparedProposals::of(&[PreparedStep {
        rule: Rule::SpellingVariants,
        display: String::new(),
        change: PreparedChange::Unify(aliases),
        rows: Vec::new(),
    }]);
    let category = |values: &[&str]| Candidate {
        kind: ProposalKind::Category,
        rule: RuleDefinition::vocabulary(values.iter().map(|value| value.to_string()).collect()),
        proposer: "test",
        display: String::new(),
        suggested_name: None,
    };
    let with_usual = prepared.with_aliases(category(&["Gehäuse", "Rahmen"]));
    let without_usual = prepared.with_aliases(category(&["Rahmen"]));
    assert_eq!(with_usual.rule.aliases["Gehause"], "Gehäuse");
    assert!(without_usual.rule.aliases.is_empty());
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
        DialectOverrides::default(),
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
fn a_prepared_step_that_removes_text_is_offered_as_ignore() {
    let (descriptions, ids) = descriptions_with_ids(5);
    let context = RowContext::new([("Nummer".to_string(), ids)]);
    let mut copy =
        suggestion(Rule::SameAsOtherColumn, descriptions.clone(), &context).expect("fires");
    copy.answer = Answer::Change;
    let prepared = copy
        .prepared_step(COLUMN, &ColumnSuffixes::default())
        .expect("a change prepares a step");
    assert!(prepared.ignores());
    assert!(!prepared.display.contains("Teil"));
    assert!(prepared.display.split(" | ").all(|id| id.len() == 7));
    let session = review(&descriptions, &[prepared]);
    assert!(session.suggests_ignoring());

    let values = prices_with_a_rare_note();
    let suggestions = Suggestions::for_column(&profile(values.clone()), &RowContext::default());
    let extracting = suggestions.prepared_steps(COLUMN, &ColumnSuffixes::default());
    let session = review(&values, &extracting);
    assert!(
        session
            .prepared_step(&session.current().unwrap().proposal().id)
            .is_some()
    );
    assert!(!session.suggests_ignoring());
}

#[test]
fn answers_to_suggestions_are_logged_with_values_as_the_privacy_setting_allows() {
    let values = prices_with_a_rare_note();
    let mut note = found(Rule::RareShapes, values.clone());
    note.answer = Answer::Leave;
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
        log.suggestion_answered(&input, COLUMN, &note).unwrap();
        let text = std::fs::read_to_string(log.path().unwrap()).unwrap();
        serde_json::from_str(text.lines().next().unwrap()).unwrap()
    };

    let full = logged(ValuePrivacy::Full);
    assert_eq!(full["event"], "suggestion_answered");
    assert_eq!(full["rule"], "rare_shapes");
    assert_eq!(full["answer"], "leave");
    assert_eq!(full["pre_set"], false);
    assert_eq!(full["rows"], RARE_ROWS.len());
    assert_eq!(full["examples"][0], "ca. 12 €");
    let hashed = logged(ValuePrivacy::Hashed);
    assert_eq!(
        hashed["examples"][0],
        ContentHash::of("ca. 12 €".as_bytes()).as_str()
    );
    assert!(logged(ValuePrivacy::None).get("examples").is_none());
}
