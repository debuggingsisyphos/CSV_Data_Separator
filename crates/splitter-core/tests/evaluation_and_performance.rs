mod support;

use splitter_core::{
    ApplyJob, ApplyOptions, ColumnSample, CsvSource, DecisionLog, DialectOverrides, FlagExtraction,
    GoldStandard, ProjectConfig, Recipe, ReviewSession, RuleDefinition, SessionInput, Step,
    TypoTolerance, ValueRange,
};
use std::path::Path;
use std::time::{Duration, Instant};
use support::{SEMICOLON, demo_path};

const SOURCE_COLUMN: &str = "Bezeichnung";

fn demo_recipe() -> Recipe {
    Recipe::load(&demo_path("recipes/notebooks.toml")).unwrap()
}

fn gold(recipe: &Recipe, text: &str) -> GoldStandard {
    let source = CsvSource::from_bytes(
        "gold.csv",
        text.as_bytes(),
        SEMICOLON,
        DialectOverrides::default(),
    )
    .unwrap();
    GoldStandard::read(&source, recipe).unwrap()
}

fn demo_gold(recipe: &Recipe) -> GoldStandard {
    gold(
        recipe,
        &std::fs::read_to_string(demo_path("notebooks_de.gold.csv")).unwrap(),
    )
}

#[test]
fn the_demo_recipe_reproduces_the_demo_gold_file() {
    let recipe = demo_recipe();
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let report = demo_gold(&recipe).evaluate(&recipe, &compiled);
    assert_eq!(report.rows, 160);
    assert_eq!(report.row_accuracy, 1.0);
    assert!(report.mismatches.is_empty());
    assert!(report.columns.iter().all(|column| column.produced));
}

#[test]
fn mismatches_name_the_line_column_and_both_values() {
    let mut recipe = demo_recipe();
    for step in recipe.steps.values_mut() {
        if let Some(extraction) = step
            .value_extraction_mut()
            .filter(|step| step.name == "RAM_GB")
        {
            extraction.range = Some(ValueRange {
                min: 2.0,
                max: 16.0,
            });
        }
    }
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let report = demo_gold(&recipe).evaluate(&recipe, &compiled);
    assert!(report.row_accuracy < 1.0 && !report.meets(1.0));
    let mismatch = &report.mismatches[0];
    assert_eq!(mismatch.column, "RAM_GB");
    assert!(mismatch.line >= 2, "lines count from the header line");
    assert_ne!(mismatch.expected, mismatch.actual);
}

#[test]
fn gold_columns_the_recipe_does_not_produce_count_as_wrong() {
    let recipe = demo_recipe();
    let gold = gold(
        &recipe,
        "Bezeichnung;Hersteller;Farbe\nDell Latitude 5440, i7-1365U, 8GB;Dell;schwarz\n",
    );
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let report = gold.evaluate(&recipe, &compiled);
    assert_eq!(report.columns[0].accuracy, 1.0);
    assert!(!report.columns[1].produced);
    assert_eq!(report.row_accuracy, 0.0);
}

#[test]
fn a_gold_file_without_expected_columns_is_rejected() {
    let recipe = demo_recipe();
    let source = CsvSource::from_bytes(
        "gold.csv",
        b"Bezeichnung\nDell Latitude 5440\n",
        SEMICOLON,
        DialectOverrides::default(),
    )
    .unwrap();
    assert!(GoldStandard::read(&source, &recipe).is_err());
}

struct GeneratedCatalog;

impl GeneratedCatalog {
    const ROWS: usize = 100_000;
    const MODELS: [(&'static str, &'static str); 6] = [
        ("Lenovo", "ThinkPad X1 Carbon Gen 11"),
        ("Lenovo", "ThinkPad T14 G4"),
        ("Dell", "Latitude 5440"),
        ("Dell", "XPS 13 Plus"),
        ("HP", "ProBook 450 G10"),
        ("HP", "EliteBook 840 G9"),
    ];
    const CPUS: [&'static str; 4] = ["i3-1315U", "i5-1335U", "i7-1355U", "i7-1365U"];
    const RAM_GB: [u32; 4] = [8, 16, 32, 64];
    const SSD_GB: [u32; 3] = [256, 512, 1024];
    const DISPLAYS: [&'static str; 3] = ["13,3\"\"", "14\"\"", "15,6\"\""];
    const SYSTEMS: [&'static str; 3] = ["Win11 Pro", "Win11 Home", "ohne Betriebssystem"];

    fn csv() -> String {
        let mut text = String::from("Artikelnummer;Bezeichnung\n");
        for row in 0..Self::ROWS {
            let mut digits = row;
            let mut pick = |options: usize| {
                let choice = digits % options;
                digits /= options;
                choice
            };
            let (brand, model) = Self::MODELS[pick(Self::MODELS.len())];
            let cpu = Self::CPUS[pick(Self::CPUS.len())];
            let ram = Self::RAM_GB[pick(Self::RAM_GB.len())];
            let ssd = Self::SSD_GB[pick(Self::SSD_GB.len())];
            let display = Self::DISPLAYS[pick(Self::DISPLAYS.len())];
            let system = Self::SYSTEMS[pick(Self::SYSTEMS.len())];
            text.push_str(&format!(
                "NB-{row};\"{brand} {model}, {cpu}, {ram}GB RAM, {ssd}GB SSD, {display}, {system}\"\n"
            ));
        }
        text
    }
}

fn assert_faster(elapsed: Duration, limit: Duration, what: &str) {
    println!("{what}: {elapsed:?} (limit {limit:?})");
    assert!(elapsed < limit, "{what} took {elapsed:?}, limit {limit:?}");
}

#[test]
#[ignore = "performance check: run with `cargo test --release -- --ignored`"]
fn a_hundred_thousand_rows_stay_within_the_time_budget() {
    const FIRST_PROPOSAL_LIMIT: Duration = Duration::from_secs(3);
    const RECOMPUTE_LIMIT: Duration = Duration::from_millis(500);
    const APPLY_LIMIT: Duration = Duration::from_secs(3);
    const EXTRA_FLAGS: [&str; 4] = ["RAM", "SSD", "Gen", "Plus"];

    let text = GeneratedCatalog::csv();
    let source = CsvSource::from_bytes(
        "catalog.csv",
        text.as_bytes(),
        SEMICOLON,
        DialectOverrides::default(),
    )
    .unwrap();
    let config = ProjectConfig::named("performance");

    let started = Instant::now();
    let values = source.column_values(SOURCE_COLUMN).unwrap();
    let rows = values.len();
    let sample = ColumnSample::evenly_spaced(SOURCE_COLUMN, values, config.proposals.sample_size);
    let mut recipe = demo_recipe();
    recipe.steps.clear();
    recipe.order.clear();
    let log = DecisionLog::discarding(&config.log, &recipe.id);
    let mut session = ReviewSession::start(
        &sample,
        SessionInput::describe(&source, rows),
        recipe,
        &config,
        Path::new("."),
        log,
        &[],
    )
    .unwrap();
    assert!(session.current().is_some());
    assert_faster(
        started.elapsed(),
        FIRST_PROPOSAL_LIMIT,
        "the first proposal",
    );

    let started = Instant::now();
    session.accept("Erste").unwrap();
    assert_faster(
        started.elapsed(),
        RECOMPUTE_LIMIT,
        "recomputing after a decision",
    );

    let mut recipe = demo_recipe();
    for step in recipe.steps.values_mut() {
        step.rule_mut().typos = TypoTolerance::Auto;
    }
    for flag in EXTRA_FLAGS {
        let rule = RuleDefinition::pattern(RuleDefinition::literal_token_pattern(flag));
        recipe.add_step(Step::ExtractFlag(FlagExtraction::new(
            &format!("Hat_{flag}"),
            SOURCE_COLUMN,
            rule,
        )));
    }
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let options = ApplyOptions {
        status_column: true,
        byte_order_mark: false,
        drift_tolerance: config.apply.drift_tolerance,
    };
    let started = Instant::now();
    let report = ApplyJob::new(&recipe, &compiled, &source)
        .unwrap()
        .run(std::io::sink(), &options)
        .unwrap()
        .into_single()
        .unwrap();
    assert_eq!(report.rows, GeneratedCatalog::ROWS);
    assert_eq!(report.steps.len(), recipe.steps.len());
    assert_faster(
        started.elapsed(),
        APPLY_LIMIT,
        "applying ten steps, tolerating typos",
    );
}

#[test]
#[ignore = "performance check: run with `cargo test --release -- --ignored`"]
fn profiling_a_hundred_thousand_rows_stays_within_the_time_budget() {
    const PROFILE_LIMIT: Duration = Duration::from_secs(2);
    const ID_COLUMN: &str = "Artikelnummer";

    let text = GeneratedCatalog::csv();
    let source = CsvSource::from_bytes(
        "catalog.csv",
        text.as_bytes(),
        SEMICOLON,
        DialectOverrides::default(),
    )
    .unwrap();
    for column in [SOURCE_COLUMN, ID_COLUMN] {
        let started = Instant::now();
        let profile = source.column_profile(column).unwrap();
        assert_eq!(profile.rows(), GeneratedCatalog::ROWS);
        assert_faster(
            started.elapsed(),
            PROFILE_LIMIT,
            &format!("the profile of {column}"),
        );
    }
}
