mod support;

use splitter_core::{
    ApplyJob, ApplyOptions, Checklist, ColumnProgress, ColumnVerdict, CompiledRecipe, CsvSource,
    DecimalMark, FieldStatus, FlagExtraction, InputSettings, OnMultiple, Placement, PlanReport,
    ReadingSettings, Recipe, RuleDefinition, SplitterError, Step, ValueExtraction, ValueRange,
    Warning, Workspace,
};
use std::path::Path;
use support::{SEMICOLON, demo_path, demo_text};

fn demo_recipe() -> Recipe {
    Recipe::load(&demo_path("recipes/notebooks.toml")).expect("demo recipe loads")
}

fn source(text: &str) -> CsvSource {
    CsvSource::from_bytes(
        "test.csv",
        text.as_bytes(),
        SEMICOLON,
        &ReadingSettings::default(),
    )
    .unwrap()
}

fn options() -> ApplyOptions {
    ApplyOptions {
        status_column: true,
        byte_order_mark: false,
        drift_tolerance: 0.05,
    }
}

fn run(recipe: &Recipe, input: &CsvSource) -> (String, splitter_core::ApplyReport) {
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let mut output = Vec::new();
    let report = ApplyJob::new(recipe, &compiled, input)
        .unwrap()
        .run(&mut output, &options())
        .unwrap()
        .into_single()
        .unwrap();
    (String::from_utf8(output).unwrap(), report)
}

fn single_step_recipe(step: Step) -> Recipe {
    let input = source("Bezeichnung\nx\n");
    let mut recipe = Recipe::new(
        "test",
        InputSettings::new("Bezeichnung", None, input.dialect()),
    );
    recipe.add_step(step);
    recipe
}

fn split_one(recipe: &Recipe, cell: &str) -> splitter_core::SplitRow {
    recipe.compile(Path::new(".")).unwrap().split(cell)
}

fn value_step(name: &str, body: &str) -> ValueExtraction {
    ValueExtraction::new(
        name,
        "Bezeichnung",
        RuleDefinition::pattern(RuleDefinition::token_pattern(body)),
    )
}

#[test]
fn recipe_round_trips_through_toml_byte_stably() {
    let recipe = demo_recipe();
    let text = recipe.to_toml();
    let reloaded = Recipe::from_toml(&text, Path::new("x.toml")).unwrap();
    assert_eq!(reloaded, recipe);
    assert_eq!(reloaded.to_toml(), text);
    assert!(text.contains("range = { min = 2.0, max = 128.0 }"));
}

#[test]
fn unknown_step_keys_are_rejected() {
    let text = demo_text("recipes/notebooks.toml")
        .replace("missing_value = \"NA\"", "missing_valeu = \"NA\"");
    let error = Recipe::from_toml(&text, Path::new("x.toml")).unwrap_err();
    assert!(error.to_string().contains("missing_valeu"));
}

#[test]
fn a_recipe_for_input_without_a_header_row_is_rejected() {
    let with_header = demo_text("recipes/notebooks.toml").replace(
        "encoding = \"utf-8\"",
        "encoding = \"utf-8\"\nhas_header = true",
    );
    assert!(Recipe::from_toml(&with_header, Path::new("x.toml")).is_ok());
    let without = with_header.replace("has_header = true", "has_header = false");
    let error = Recipe::from_toml(&without, Path::new("x.toml")).unwrap_err();
    assert!(matches!(error, SplitterError::InvalidRecipe(_)));
    assert!(error.to_string().contains("has_header"));
}

#[test]
fn newer_format_versions_are_rejected() {
    let text =
        demo_text("recipes/notebooks.toml").replace("format_version = 1", "format_version = 99");
    assert!(matches!(
        Recipe::from_toml(&text, Path::new("x.toml")),
        Err(SplitterError::UnsupportedFormat { found: 99, .. })
    ));
}

#[test]
fn order_must_list_every_step() {
    let text = demo_text("recipes/notebooks.toml").replace("    \"stp_os\",\n", "");
    assert!(Recipe::from_toml(&text, Path::new("x.toml")).is_err());
}

#[test]
fn output_columns_must_not_exist_in_the_input() {
    let recipe = demo_recipe();
    let input = source("Artikelnummer;Bezeichnung;CPU\n1;x;y\n");
    let compiled = recipe.compile(Path::new(".")).unwrap();
    assert!(ApplyJob::new(&recipe, &compiled, &input).is_err());
}

#[test]
fn notebooks_with_every_combination_of_missing_fields_match_the_gold_file() {
    let recipe = demo_recipe();
    let compiled = recipe.compile(Path::new(".")).unwrap();
    let gold = source(&demo_text("notebooks_de.gold.csv"));
    let headers = gold.headers().to_vec();
    for record in gold.records() {
        let record = record.unwrap();
        let split = compiled.split(&record[0]);
        let mut actual: Vec<String> = split
            .fields
            .iter()
            .map(|field| field.value.clone())
            .collect();
        actual.push(split.residual.text().to_string());
        assert_eq!(
            actual,
            record[1..],
            "row '{}' ({:?})",
            record[0],
            &headers[1..]
        );
    }
}

#[test]
fn apply_inserts_new_columns_after_the_source_and_reports_statuses() {
    let (output, report) = run(&demo_recipe(), &source(&demo_text("notebooks_de.csv")));
    let header = output.lines().next().unwrap();
    assert_eq!(
        header,
        "Artikelnummer;Bezeichnung;Hersteller;CPU;RAM_GB;SSD_GB;Display_Zoll;Betriebssystem;Modell;Bezeichnung_Status"
    );
    assert_eq!(report.rows, 160);
    let ram = report
        .steps
        .iter()
        .find(|step| step.column == "RAM_GB")
        .unwrap();
    assert_eq!(ram.rows_with(FieldStatus::Matched), 80);
    assert_eq!(ram.rows_with(FieldStatus::NotMentioned), 80);
    assert!((ram.coverage - 0.5).abs() < f64::EPSILON);
}

#[test]
fn apply_output_is_deterministic() {
    let input = source(&demo_text("notebooks_de.csv"));
    assert_eq!(run(&demo_recipe(), &input).0, run(&demo_recipe(), &input).0);
}

#[test]
fn placement_end_appends_new_columns() {
    let mut recipe = demo_recipe();
    recipe.output.placement = Placement::End;
    let (output, _) = run(&recipe, &source("Bezeichnung;Artikelnummer\nHP x;1\n"));
    assert!(output.starts_with("Bezeichnung;Artikelnummer;Hersteller"));
}

#[test]
fn ambiguous_matches_leave_the_field_empty_by_default() {
    let recipe = single_step_recipe(Step::ExtractValue(value_step("RAM", r"(\d+)\s?GB")));
    let field = &split_one(&recipe, "16GB, 512GB").fields[0];
    assert_eq!(
        (field.value.as_str(), field.status),
        ("", FieldStatus::Ambiguous)
    );
}

#[test]
fn on_multiple_options_choose_first_last_or_join() {
    let expectations = [
        (OnMultiple::First, "16"),
        (OnMultiple::Last, "512"),
        (OnMultiple::Join, "16|512"),
    ];
    for (on_multiple, expected) in expectations {
        let mut step = value_step("RAM", r"(\d+)\s?GB");
        step.on_multiple = on_multiple;
        let recipe = single_step_recipe(Step::ExtractValue(step));
        assert_eq!(split_one(&recipe, "16GB, 512GB").fields[0].value, expected);
    }
}

#[test]
fn the_same_value_found_twice_is_not_ambiguous() {
    let recipe = single_step_recipe(Step::ExtractValue(value_step("RAM", r"(\d+)\s?GB")));
    let field = &split_one(&recipe, "16GB / 16GB").fields[0];
    assert_eq!(
        (field.value.as_str(), field.status),
        ("16", FieldStatus::Matched)
    );
    let mut joining = value_step("RAM", r"(\d+)\s?GB");
    joining.on_multiple = OnMultiple::Join;
    let recipe = single_step_recipe(Step::ExtractValue(joining));
    assert_eq!(split_one(&recipe, "8GB, 16GB, 8GB").fields[0].value, "8|16");
    let mut last = value_step("RAM", r"(\d+)\s?GB");
    last.on_multiple = OnMultiple::Last;
    let recipe = single_step_recipe(Step::ExtractValue(last));
    assert_eq!(split_one(&recipe, "8GB, 16GB, 8GB").fields[0].value, "8");
}

#[test]
fn range_resolves_ambiguity_and_reports_out_of_range() {
    let mut step = value_step("RAM", r"(\d+)\s?GB");
    step.range = Some(ValueRange::between(2.0, 256.0));
    step.missing_value = "NA".into();
    let recipe = single_step_recipe(Step::ExtractValue(step));
    assert_eq!(split_one(&recipe, "16GB, 512GB").fields[0].value, "16");
    let field = &split_one(&recipe, "512GB").fields[0];
    assert_eq!(
        (field.value.as_str(), field.status),
        ("NA", FieldStatus::OutOfRange)
    );
}

#[test]
fn a_range_reads_numbers_with_its_decimal_mark() {
    let reading = |mark: DecimalMark, text: &str, number: f64| {
        ValueRange {
            decimal_mark: Some(mark),
            ..ValueRange::between(number, number)
        }
        .admits(text)
    };
    let unreadable = |mark: DecimalMark, text: &str| {
        !ValueRange {
            decimal_mark: Some(mark),
            ..ValueRange::between(f64::MIN, f64::MAX)
        }
        .admits(text)
    };
    assert!(reading(DecimalMark::Comma, "1.299", 1299.0));
    assert!(reading(DecimalMark::Comma, "1.299,00", 1299.0));
    assert!(reading(DecimalMark::Comma, "15,6", 15.6));
    assert!(unreadable(DecimalMark::Comma, "3.60"));
    assert!(reading(DecimalMark::Comma, "1,299", 1.299));
    assert!(reading(DecimalMark::Point, "1.299", 1.299));
    assert!(unreadable(DecimalMark::Point, "1.299,00"));
    assert!(unreadable(DecimalMark::Point, "15,6"));
    assert!(reading(DecimalMark::Point, "3.60", 3.6));
    assert!(reading(DecimalMark::Point, "1,299", 1299.0));
}

#[test]
fn a_range_without_a_decimal_mark_reads_numbers_as_before() {
    let range = ValueRange::between(1.0, 2.0);
    assert!(range.admits("1.299"));
    assert!(!range.admits("1.299,00"));
    assert!(range.admits("1,299"));
    assert!(!demo_recipe().to_toml().contains("decimal_mark"));
}

#[test]
fn range_accepts_german_decimal_commas() {
    assert!(ValueRange::between(0.5, 7.0).admits("3,60"));
    assert!(!ValueRange::between(0.5, 7.0).admits("abc"));
}

#[test]
fn unrecognized_marks_empty_fields_whose_shape_remains_in_the_residual() {
    let mut step = value_step("RAM", r"(\d+)\s?GB\s+RAM");
    step.provenance.stats = Some(splitter_core::CreationStats {
        coverage: 1.0,
        uniqueness: 1.0,
        signatures: vec!["#gb".into()],
    });
    let recipe = single_step_recipe(Step::ExtractValue(step));
    assert_eq!(
        split_one(&recipe, "8GB DDR4 RAM").fields[0].status,
        FieldStatus::Unrecognized
    );
    assert_eq!(
        split_one(&recipe, "Notebook").fields[0].status,
        FieldStatus::NotMentioned
    );
}

#[test]
fn flags_distinguish_not_mentioned_from_explicit_absence() {
    let mut flag = FlagExtraction::new(
        "mit_Kuehler",
        "Bezeichnung",
        RuleDefinition::pattern(RuleDefinition::literal_token_pattern("Kühler"))
            .with_unless(Some(r"(?i)\bohne\s+Kühler".into())),
    );
    flag.false_value = Some(String::new());
    let recipe = single_step_recipe(Step::ExtractFlag(flag));
    assert_eq!(split_one(&recipe, "boxed mit Kühler").fields[0].value, "1");
    assert_eq!(split_one(&recipe, "boxed ohne Kühler").fields[0].value, "");
    assert_eq!(split_one(&recipe, "tray").fields[0].value, "");
    assert_eq!(
        split_one(&recipe, "boxed ohne Kühler").residual.text(),
        "boxed ohne Kühler"
    );
}

#[test]
fn residual_collapses_separators_and_keeps_decimal_commas() {
    let recipe = single_step_recipe(Step::ExtractValue(value_step(
        "Takt",
        r"(\d+(?:[.,]\d+)?)\s?GHz",
    )));
    let split = split_one(&recipe, "Intel, 3,60GHz, Preis 3,5 / boxed");
    assert_eq!(split.residual.text(), "Intel Preis 3,5 boxed");
    assert!(!split.residual.is_contiguous());
    let tail = split_one(&recipe, "ThinkPad X1 Carbon, 3,60GHz");
    assert!(tail.residual.is_contiguous());
}

#[test]
fn cleaned_spaces_are_single_before_splitting_and_saved_only_when_set() {
    let mut recipe = single_step_recipe(Step::ExtractValue(value_step("Maß", r"(\d+ mm)")));
    assert!(!recipe.to_toml().contains("clean_spaces"));
    assert_eq!(split_one(&recipe, " 45  mm rot").fields[0].value, "");
    recipe.input.clean_spaces = true;
    let split = split_one(&recipe, " 45  mm\u{A0} rot ");
    assert_eq!(split.fields[0].value, "45 mm");
    assert_eq!(split.residual.text(), "rot");
    let reloaded = Recipe::from_toml(&recipe.to_toml(), Path::new("test.toml")).unwrap();
    assert!(reloaded.input.clean_spaces);
}

#[test]
fn status_column_lists_fields_needing_attention() {
    let recipe = single_step_recipe(Step::ExtractValue(value_step("RAM", r"(\d+)\s?GB")));
    let (output, report) = run(&recipe, &source("Bezeichnung\n\"16GB, 32GB\"\n8GB\n"));
    assert!(output.contains(";RAM:ambiguous"));
    assert!(report.has_warnings());
}

#[test]
fn compiled_recipe_exposes_covered_spans_for_previews() {
    let compiled: CompiledRecipe = demo_recipe().compile(Path::new(".")).unwrap();
    let spans = compiled.covered_spans("HP ProBook 450 G10, 16GB RAM");
    assert!(spans.iter().any(|span| span.start == 0));
}

fn named_source(file_name: &str, text: &str) -> CsvSource {
    CsvSource::from_bytes(
        file_name,
        text.as_bytes(),
        SEMICOLON,
        &ReadingSettings::default(),
    )
    .unwrap()
}

fn recipe_for(column: &str, source: &CsvSource) -> Recipe {
    Recipe::new(column, InputSettings::new(column, None, source.dialect()))
}

const TWO_TEXT_COLUMNS: &str = "Nummer;Bezeichnung;Zubehör\n\
    1;Intel Core i7, 12C/20T, 3,60GHz, boxed;Kabel 2m, schwarz, USB-C\n\
    2;AMD Ryzen 5, 6C/12T, 4,70GHz, tray;Netzteil 65W, weiß\n";

#[test]
fn a_recipe_is_finished_once_its_leftover_column_is_named() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let source = named_source("artikel.csv", TWO_TEXT_COLUMNS);
    assert_eq!(
        workspace.column_progress(&source, "Bezeichnung"),
        ColumnProgress::Open
    );
    let path = workspace.own_recipe_path(&source, "Bezeichnung");
    let mut recipe = recipe_for("Bezeichnung", &source);
    recipe.save(&path).unwrap();
    assert_eq!(
        workspace.column_progress(&source, "Bezeichnung"),
        ColumnProgress::Started
    );
    recipe.output.residual_column = "Modell".to_string();
    recipe.save(&path).unwrap();
    assert_eq!(
        workspace.column_progress(&source, "Bezeichnung"),
        ColumnProgress::Finished
    );
}

#[test]
fn a_recipe_is_named_after_the_file_and_then_after_the_column() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let source = named_source("artikel.csv", TWO_TEXT_COLUMNS);
    let first = workspace.own_recipe_path(&source, "Bezeichnung");
    assert_eq!(first, directory.path().join("artikel.toml"));
    recipe_for("Bezeichnung", &source).save(&first).unwrap();
    assert_eq!(workspace.own_recipe_path(&source, "Bezeichnung"), first);
    assert_eq!(
        workspace.own_recipe_path(&source, "Zubehör"),
        directory.path().join("artikel_Zubehör.toml")
    );
}

#[test]
fn columns_whose_names_look_alike_never_share_a_recipe_file() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let source = named_source("artikel.csv", "Id;A B;A_B;A-B;A.B\n1;x;y;z;w\n");
    for column in ["A B", "A_B"] {
        let path = workspace.own_recipe_path(&source, column);
        recipe_for(column, &source).save(&path).unwrap();
    }
    std::fs::write(directory.path().join("artikel_A_B_2.toml"), "not a recipe").unwrap();
    let third = workspace.own_recipe_path(&source, "A-B");
    assert_eq!(third, directory.path().join("artikel_A_B_3.toml"));
    recipe_for("A-B", &source).save(&third).unwrap();
    assert_eq!(
        workspace.own_recipe_path(&source, "A.B"),
        directory.path().join("artikel_A_B_4.toml")
    );
    assert_eq!(
        workspace.own_recipe_path(&source, "A_B"),
        directory.path().join("artikel_A_B.toml")
    );
    assert_eq!(workspace.own_recipe_path(&source, "A-B"), third);
}

#[test]
fn the_recipe_shelf_lists_the_recipes_for_a_column() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let source = named_source("artikel.csv", TWO_TEXT_COLUMNS);
    recipe_for("Bezeichnung", &source)
        .save(&workspace.recipe_path("januar"))
        .unwrap();
    recipe_for("Zubehör", &source)
        .save(&workspace.recipe_path("zubehoer"))
        .unwrap();
    std::fs::write(directory.path().join("notes.toml"), "title = 'no recipe'").unwrap();
    let shelf = workspace.recipe_shelf();
    let names: Vec<String> = shelf
        .for_column("Bezeichnung")
        .map(|stored| stored.name())
        .collect();
    assert_eq!(names, ["januar"]);
}

fn project_workspace(directory: &Path) -> Workspace {
    Workspace::of_project(splitter_core::project::Project::init(directory).unwrap())
}

#[test]
fn column_verdicts_are_kept_in_a_readable_checklist() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project_workspace(directory.path());
    let mut checklist = workspace.checklist().unwrap();
    checklist.set_verdict(
        "exports/januar.csv",
        "Artikelnummer",
        Some(ColumnVerdict::keep()),
    );
    let split = ColumnVerdict::Split {
        recipe: "recipes/januar.toml".to_string(),
        done: true,
    };
    checklist.set_verdict("exports/januar.csv", "Bezeichnung", Some(split.clone()));
    workspace.save_checklist(&checklist).unwrap();

    let text = std::fs::read_to_string(directory.path().join("checks.toml")).unwrap();
    assert!(text.contains("verdict = \"keep\""), "{text}");
    assert!(text.contains("recipe = \"recipes/januar.toml\""), "{text}");
    let reloaded = workspace.checklist().unwrap();
    assert_eq!(reloaded, checklist);
    assert_eq!(
        reloaded.verdict("exports/januar.csv", "Bezeichnung"),
        Some(&split)
    );
    assert!(split.is_settled());
}

#[test]
fn clearing_the_last_verdict_of_a_file_removes_the_file() {
    let mut checklist = Checklist::default();
    checklist.set_verdict("a.csv", "Nummer", Some(ColumnVerdict::keep()));
    checklist.set_verdict("a.csv", "Nummer", None);
    assert!(checklist.files.is_empty());
    let unfinished = ColumnVerdict::Split {
        recipe: "a.toml".to_string(),
        done: false,
    };
    assert!(!unfinished.is_settled());
}

#[test]
fn without_a_project_no_checklist_is_written() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let mut checklist = workspace.checklist().unwrap();
    checklist.set_verdict("a.csv", "Nummer", Some(ColumnVerdict::keep()));
    workspace.save_checklist(&checklist).unwrap();
    assert!(
        std::fs::read_dir(directory.path())
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn files_are_named_relative_to_the_project() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project_workspace(directory.path());
    let file = directory.path().join("exports").join("januar.csv");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "Nummer\n1\n").unwrap();
    assert_eq!(workspace.project_path(&file), "exports/januar.csv");
}

#[test]
fn checked_columns_are_logged_without_a_recipe() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project_workspace(directory.path());
    let source = named_source("artikel.csv", TWO_TEXT_COLUMNS);
    let input = splitter_core::SessionInput::describe(&source, 2);
    let mut log = workspace.checks_log().unwrap();
    log.column_checked(&input, "Nummer", Some(&ColumnVerdict::keep()))
        .unwrap();
    log.column_checked(&input, "Nummer", None).unwrap();
    let text = std::fs::read_to_string(log.path().unwrap()).unwrap();
    let records: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(records[0]["event"], "column_checked");
    assert_eq!(records[0]["column"], "Nummer");
    assert_eq!(records[0]["outcome"]["verdict"], "keep");
    assert!(records[0].get("recipe_id").is_none());
    assert!(records[1]["outcome"].is_null());
}

const TWO_COLUMNS: &str = "Nummer;Bezeichnung;Zubehör\n\
    1;Intel Core i7, 16GB;Kabel 2m\n\
    2;AMD Ryzen 5, 8GB;Kabel 1m\n";

fn column_recipe(column: &str, output: &str, body: &str) -> Recipe {
    let input = source(TWO_COLUMNS);
    let mut recipe = Recipe::new(column, InputSettings::new(column, None, input.dialect()));
    recipe.add_step(Step::ExtractValue(ValueExtraction::new(
        output,
        column,
        RuleDefinition::pattern(RuleDefinition::token_pattern(body)),
    )));
    recipe
}

fn run_plan(recipes: &[Recipe], input: &CsvSource) -> splitter_core::Result<(String, PlanReport)> {
    let compiled: Vec<CompiledRecipe> = recipes
        .iter()
        .map(|recipe| recipe.compile(Path::new(".")).unwrap())
        .collect();
    let mut output = Vec::new();
    let report = ApplyJob::for_plan(recipes.iter().zip(&compiled).collect(), input)?
        .run(&mut output, &options())?;
    Ok((String::from_utf8(output).unwrap(), report))
}

#[test]
fn several_recipes_write_one_file_with_columns_after_each_source() {
    let recipes = [
        column_recipe("Zubehör", "Laenge_m", r"(\d+)m"),
        column_recipe("Bezeichnung", "RAM_GB", r"(\d+)GB"),
    ];
    let (text, report) = run_plan(&recipes, &source(TWO_COLUMNS)).unwrap();
    let mut lines = text.lines();
    assert_eq!(
        lines.next().unwrap(),
        "Nummer;Bezeichnung;RAM_GB;Bezeichnung_Rest;Bezeichnung_Status;\
         Zubehör;Laenge_m;Zubehör_Rest;Zubehör_Status"
    );
    assert!(
        lines
            .next()
            .unwrap()
            .starts_with("1;Intel Core i7, 16GB;16;Intel Core i7;;Kabel 2m;2;Kabel;")
    );
    assert_eq!(report.rows, 2);
    let recipe_names: Vec<&str> = report
        .recipes
        .iter()
        .map(|recipe| recipe.recipe.as_str())
        .collect();
    assert_eq!(recipe_names, ["Zubehör", "Bezeichnung"]);
}

#[test]
fn a_plan_report_lists_its_recipes_and_a_single_report_keeps_its_format() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let input = source(TWO_COLUMNS);
    let recipes = [
        column_recipe("Bezeichnung", "RAM_GB", r"(\d+)GB"),
        column_recipe("Zubehör", "Laenge_m", r"(\d+)m"),
    ];
    let both = workspace.default_output(&recipes, &input);
    assert_eq!(both, directory.path().join("test_split.csv"));
    workspace
        .apply(&recipes, &input, &both, &options())
        .unwrap();
    let plan: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(Workspace::report_path(&both)).unwrap())
            .unwrap();
    assert_eq!(plan["recipes"].as_array().unwrap().len(), 2);

    let single = workspace.default_output(&recipes[..1], &input);
    workspace
        .apply(&recipes[..1], &input, &single, &options())
        .unwrap();
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(Workspace::report_path(&single)).unwrap())
            .unwrap();
    assert!(report.get("recipes").is_none());
    assert_eq!(report["recipe"], "Bezeichnung");
}

#[test]
fn two_recipes_for_one_column_are_rejected() {
    let recipes = [
        column_recipe("Bezeichnung", "RAM_GB", r"(\d+)GB"),
        column_recipe("Bezeichnung", "CPU", r"(i\d)"),
    ];
    let error = run_plan(&recipes, &source(TWO_COLUMNS)).unwrap_err();
    assert!(error.to_string().contains("two recipes split the column"));
}

#[test]
fn recipes_must_not_write_the_same_output_column() {
    let recipes = [
        column_recipe("Bezeichnung", "Wert", r"(\d+)GB"),
        column_recipe("Zubehör", "Wert", r"(\d+)m"),
    ];
    let error = run_plan(&recipes, &source(TWO_COLUMNS)).unwrap_err();
    assert!(error.to_string().contains("'Wert' would be written twice"));
}

const RAGGED: &str = "Id;Bez;Preis\n\
    1;Intel Core i5, 16GB;100\n\
    2;Intel Core i7, 16GB;200;EXTRA\n\
    3;AMD Ryzen, 8GB\n";

fn ram_recipe_for_bez(input: &CsvSource, key_column: Option<&str>) -> Recipe {
    let mut recipe = Recipe::new(
        "ragged",
        InputSettings::new("Bez", key_column.map(str::to_string), input.dialect()),
    );
    let step = ValueExtraction::new(
        "RAM",
        "Bez",
        RuleDefinition::pattern(RuleDefinition::token_pattern(r"(\d+)GB")),
    );
    recipe.add_step(Step::ExtractValue(step));
    recipe
}

#[test]
fn rows_with_extra_fields_are_a_warning_and_short_rows_are_counted() {
    let input = source(RAGGED);
    let (_, report) = run(&ram_recipe_for_bez(&input, None), &input);
    let ragged = &report.ragged_rows;
    assert_eq!(ragged.extra_fields.rows, 1);
    assert_eq!(ragged.extra_fields.examples, ["line 3"]);
    assert_eq!(ragged.missing_fields.rows, 1);
    assert_eq!(ragged.missing_fields.examples, ["line 4"]);
    let ragged_warnings: Vec<&Warning> = report
        .warnings
        .iter()
        .filter(|warning| matches!(warning, Warning::ExtraFields { .. }))
        .collect();
    assert_eq!(
        ragged_warnings,
        [&Warning::ExtraFields {
            rows: 1,
            examples: vec!["line 3".to_string()]
        }]
    );
    assert!(
        ragged_warnings[0]
            .to_string()
            .contains("more fields than the header")
    );

    let (_, keyed) = run(&ram_recipe_for_bez(&input, Some("Id")), &input);
    assert_eq!(keyed.ragged_rows.extra_fields.examples, ["2"]);
    assert_eq!(input.profile().unwrap().ragged, report.ragged_rows);
}

#[test]
fn short_rows_alone_raise_no_warning() {
    let input = source("Id;Bez;Preis\n1;Intel Core i5, 16GB;100\n2;AMD Ryzen, 8GB\n");
    let (_, report) = run(&ram_recipe_for_bez(&input, None), &input);
    assert_eq!(report.ragged_rows.missing_fields.rows, 1);
    assert!(
        !report
            .warnings
            .iter()
            .any(|warning| matches!(warning, Warning::ExtraFields { .. }))
    );
}

fn partial_files_in(directory: &Path) -> Vec<String> {
    std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".partial"))
        .collect()
}

#[test]
fn a_failed_apply_keeps_the_previous_output_and_leaves_no_partial_file() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let input = source(RAGGED);
    let recipe = ram_recipe_for_bez(&input, None);
    let output = directory.path().join("split.csv");
    std::fs::write(&output, "previous output").unwrap();
    std::fs::create_dir(Workspace::report_path(&output)).unwrap();
    let applied = workspace.apply(&[recipe], &input, &output, &workspace.apply_options());
    assert!(applied.is_err());
    assert_eq!(std::fs::read_to_string(&output).unwrap(), "previous output");
    assert!(partial_files_in(directory.path()).is_empty());
}

#[test]
fn a_file_dropped_before_it_is_complete_leaves_the_target_as_it_was() {
    use std::io::Write as _;
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("recipe.toml");
    std::fs::write(&target, "old").unwrap();
    let mut abandoned = splitter_core::ReplacingFile::create(&target).unwrap();
    abandoned.write_all(b"half of the new").unwrap();
    drop(abandoned);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "old");
    assert!(partial_files_in(directory.path()).is_empty());

    splitter_core::ReplacingFile::write_all_to(&target, b"new").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "new");
    assert!(partial_files_in(directory.path()).is_empty());
}

#[test]
fn columns_that_take_the_same_text_are_a_warning() {
    let input = source("Bezeichnung\n16GB\nohne\n8 GB\n");
    let mut recipe = single_step_recipe(Step::ExtractValue(value_step("RAM", r"(\d+)\s?GB")));
    recipe.add_step(Step::ExtractValue(value_step("Speicher", r"(\d+\s?GB)")));
    let (_, report) = run(&recipe, &input);
    let overlapping: Vec<&Warning> = report
        .warnings
        .iter()
        .filter(|warning| matches!(warning, Warning::OverlappingClaims { .. }))
        .collect();
    assert_eq!(
        overlapping,
        [&Warning::OverlappingClaims {
            first_column: "RAM".to_string(),
            second_column: "Speicher".to_string(),
            rows: 2,
            examples: vec!["row 1".to_string(), "row 3".to_string()],
        }]
    );
    assert!(overlapping[0].needs_review());
}

#[test]
fn columns_that_take_different_text_raise_no_overlap_warning() {
    let input = source("Bezeichnung\n16GB RAM 512GB SSD\n");
    let mut recipe = single_step_recipe(Step::ExtractValue(value_step("RAM", r"(\d+)\s?GB\s?RAM")));
    recipe.add_step(Step::ExtractValue(value_step("SSD", r"(\d+)\s?GB\s?SSD")));
    let (_, report) = run(&recipe, &input);
    assert!(
        !report
            .warnings
            .iter()
            .any(|warning| matches!(warning, Warning::OverlappingClaims { .. }))
    );
}

#[test]
fn outside_a_project_the_output_takes_the_fingerprint_only_when_another_input_has_the_name() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let recipes = [column_recipe("Bezeichnung", "RAM_GB", r"(\d+)GB")];
    let first = source(TWO_COLUMNS);
    let output = workspace.default_output(&recipes, &first);
    workspace
        .apply(&recipes, &first, &output, &options())
        .unwrap();
    assert_eq!(workspace.default_output(&recipes, &first), output);

    let other = source(&TWO_COLUMNS.replace("16GB", "32GB"));
    let other_output = workspace.default_output(&recipes, &other);
    assert_ne!(other_output, output);
    assert!(
        other_output
            .to_string_lossy()
            .contains(other.fingerprint().short())
    );
}

#[test]
fn a_project_file_that_does_not_read_is_reported_not_taken_for_no_project() {
    let directory = tempfile::tempdir().unwrap();
    assert!(
        Workspace::locate(directory.path())
            .unwrap()
            .project()
            .is_none()
    );
    std::fs::write(directory.path().join("project.toml"), "[[[").unwrap();
    assert!(Workspace::locate(directory.path()).is_err());
}

#[test]
fn an_invalid_pattern_names_its_step_and_its_place_in_the_recipe() {
    let text =
        demo_text("recipes/notebooks.toml").replacen("pattern = '(?i)", "pattern = '((?i)", 1);
    let error = Recipe::from_toml(&text, Path::new("broken.toml")).unwrap_err();
    let problem = error.problem();
    assert!(problem.summary.contains("CPU"), "{}", problem.summary);
    assert!(
        problem
            .location
            .is_some_and(|location| location.to_string().starts_with("broken.toml:")),
        "{error}"
    );
}
