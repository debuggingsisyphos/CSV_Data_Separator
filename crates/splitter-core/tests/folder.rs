mod support;

use splitter_core::project::Project;
use splitter_core::{
    AcceptedFile, Checklist, ColumnVerdict, ContentHash, CsvFolder, FilePlan, FileState,
    FolderSummary, InputSettings, REPORT_VERSION, Recipe, RuleDefinition, SessionInput, ShapeTally,
    SplitterError, Step, ValueExtraction, ValueRange, Warning, Workspace,
};
use std::path::Path;
use support::SEMICOLON;

const ARTICLES: &str = "Nummer;Bezeichnung;Zubehör\n\
    1;Intel Core i7, 16GB;Kabel 2m\n\
    2;AMD Ryzen 5, 8GB;Kabel 1m\n";
const ROWS: usize = 2;

fn project(directory: &Path) -> Workspace {
    Workspace::of_project(Project::init(directory).unwrap())
}

fn write(directory: &Path, name: &str, text: &str) {
    let path = directory.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn accepted(text: &str, output: Option<&str>) -> AcceptedFile {
    AcceptedFile {
        sha256: ContentHash::of(text.as_bytes()),
        rows: ROWS,
        output: output.map(str::to_string),
        characters: None,
    }
}

fn split_with(recipe: &str) -> ColumnVerdict {
    ColumnVerdict::Split {
        recipe: recipe.to_string(),
        done: true,
    }
}

fn checked_file(checklist: &mut Checklist, file: &str, text: &str, output: Option<&str>) {
    checklist.set_verdict(file, "Nummer", Some(ColumnVerdict::keep()));
    checklist.set_verdict(file, "Bezeichnung", Some(split_with("recipes/a.toml")));
    checklist.set_verdict(file, "Zubehör", Some(ColumnVerdict::keep()));
    checklist.accept(file, accepted(text, output));
}

fn column_recipe(column: &str, output: &str, body: &str) -> Recipe {
    let source = splitter_core::CsvSource::from_bytes(
        "artikel.csv",
        ARTICLES.as_bytes(),
        SEMICOLON,
        &Default::default(),
    )
    .unwrap();
    let mut recipe = Recipe::new(column, InputSettings::new(column, None, source.dialect()));
    recipe.add_step(Step::ExtractValue(ValueExtraction::new(
        output,
        column,
        RuleDefinition::pattern(RuleDefinition::token_pattern(body)),
    )));
    recipe
}

#[test]
fn a_folder_lists_its_csv_files_with_their_states() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let workspace = project(root);
    for name in [
        "a.csv",
        "b.csv",
        "c.CSV",
        "d.csv",
        "a.gold.csv",
        "sub/e.csv",
    ] {
        write(root, name, ARTICLES);
    }
    write(root, "notes.txt", "not data");
    let mut checklist = workspace.checklist().unwrap();
    checklist.set_verdict("b.csv", "Nummer", Some(ColumnVerdict::keep()));
    checked_file(&mut checklist, "c.CSV", ARTICLES, None);
    checked_file(&mut checklist, "d.csv", "an earlier delivery", None);
    workspace.save_checklist(&checklist).unwrap();

    let folder = CsvFolder::read(&workspace, root).unwrap();
    let states: Vec<(String, FileState)> = folder
        .files
        .iter()
        .map(|file| (file.name(), file.state))
        .collect();
    assert_eq!(
        states,
        [
            ("a.csv".to_string(), FileState::New),
            ("b.csv".to_string(), FileState::InProgress),
            ("c.CSV".to_string(), FileState::Accepted),
            ("d.csv".to_string(), FileState::Changed),
        ]
    );
    assert_eq!(folder.accepted(), 1);
    assert!(!folder.is_done());
    let next = |after: &str| folder.next_open(&root.join(after)).unwrap().name();
    assert_eq!(next("b.csv"), "d.csv");
    assert_eq!(next("d.csv"), "a.csv");
}

#[test]
fn changing_a_verdict_reopens_an_accepted_file() {
    let mut checklist = Checklist::default();
    checked_file(&mut checklist, "a.csv", ARTICLES, None);
    checklist.set_verdict("a.csv", "Zubehör", Some(split_with("recipes/b.toml")));
    assert!(checklist.file("a.csv").unwrap().accepted.is_none());
}

#[test]
fn a_file_with_the_same_columns_finds_the_last_accepted_one() {
    let mut checklist = Checklist::default();
    checked_file(&mut checklist, "januar.csv", ARTICLES, None);
    checked_file(&mut checklist, "februar.csv", ARTICLES, None);
    checklist.set_verdict("maerz.csv", "Nummer", Some(ColumnVerdict::keep()));
    let headers = ["Zubehör", "Nummer", "Bezeichnung"].map(String::from);
    let (file, checked) = checklist.accepted_with_columns(&headers).unwrap();
    assert_eq!(file, "januar.csv");
    assert_eq!((checked.kept_columns(), checked.split_columns()), (2, 1));
    let other_headers = ["Nummer", "Bezeichnung"].map(String::from);
    assert!(checklist.accepted_with_columns(&other_headers).is_none());
}

#[test]
fn accepted_checks_are_kept_in_the_checklist_file() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project(directory.path());
    let mut checklist = workspace.checklist().unwrap();
    checked_file(&mut checklist, "a.csv", ARTICLES, Some("out/a_split.csv"));
    workspace.save_checklist(&checklist).unwrap();
    let text = std::fs::read_to_string(directory.path().join("checks.toml")).unwrap();
    assert!(text.contains("output = \"out/a_split.csv\""), "{text}");
    assert_eq!(workspace.checklist().unwrap(), checklist);
}

#[test]
fn the_summary_counts_accepted_files_columns_and_written_rows() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let workspace = project(root);
    for name in ["a.csv", "b.csv", "c.csv"] {
        write(root, name, ARTICLES);
    }
    let mut checklist = workspace.checklist().unwrap();
    checked_file(&mut checklist, "a.csv", ARTICLES, Some("out/a.csv"));
    checked_file(&mut checklist, "b.csv", ARTICLES, None);
    workspace.save_checklist(&checklist).unwrap();
    let summary = CsvFolder::read(&workspace, root).unwrap().summary();
    assert_eq!(
        summary,
        FolderSummary {
            files: 2,
            columns_kept: 4,
            columns_split: 2,
            rows_written: ROWS,
        }
    );
}

#[test]
fn a_dry_run_reports_every_recipe_and_writes_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project(directory.path());
    write(directory.path(), "artikel.csv", ARTICLES);
    let source = workspace
        .open_csv(&directory.path().join("artikel.csv"), &Default::default())
        .unwrap();
    let recipes = [
        column_recipe("Bezeichnung", "RAM_GB", r"(\d+)GB"),
        column_recipe("Zubehör", "Laenge_m", r"(\d+)m"),
    ];
    let report = workspace.dry_run(&recipes, &source).unwrap();
    assert_eq!(report.rows, ROWS);
    assert_eq!(report.recipes.len(), recipes.len());
    assert!(!report.has_warnings());
    let out = directory.path().join("out");
    assert!(!out.exists() || std::fs::read_dir(out).unwrap().next().is_none());
}

#[test]
fn accepted_files_are_logged() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project(directory.path());
    let source = splitter_core::CsvSource::from_bytes(
        "artikel.csv",
        ARTICLES.as_bytes(),
        SEMICOLON,
        &Default::default(),
    )
    .unwrap();
    let mut log = workspace.checks_log().unwrap();
    log.file_accepted(&SessionInput::describe(&source, ROWS), Some("out/a.csv"))
        .unwrap();
    let text = std::fs::read_to_string(log.path().unwrap()).unwrap();
    let record: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(record["event"], "file_accepted");
    assert_eq!(record["rows"], ROWS);
    assert_eq!(record["output"], "out/a.csv");
    assert_eq!(record["sha256"], source.fingerprint().as_str());
}

#[test]
fn a_reading_set_for_a_file_is_kept_in_the_project_and_logged() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project(directory.path());
    let titled = format!("Artikelexport M\u{e4}rz;;\n{ARTICLES}");
    write(directory.path(), "exporte/maerz.csv", &titled);
    let path = directory.path().join("exporte/maerz.csv");
    let default = workspace.reading_of(&path).unwrap();
    let error = workspace.open_csv(&path, &default).err().unwrap();
    let SplitterError::HeaderFurtherDown(header_row) = error else {
        panic!("the title is noticed: {error}");
    };

    let reading = default.with_header_row(header_row);
    let source = workspace.open_csv(&path, &reading).unwrap();
    workspace.remember_reading(&path, &source).unwrap();

    assert_eq!(workspace.reading_of(&path).unwrap(), reading);
    let checklist = workspace.checklist().unwrap();
    assert!(
        checklist
            .file("exporte/maerz.csv")
            .unwrap()
            .reading
            .is_some()
    );
    let log_dir = workspace.project().unwrap().log_dir();
    let logged: Vec<serde_json::Value> = std::fs::read_dir(log_dir)
        .unwrap()
        .flat_map(|entry| {
            std::fs::read_to_string(entry.unwrap().path())
                .unwrap()
                .lines()
                .map(String::from)
                .collect::<Vec<_>>()
        })
        .map(|line| serde_json::from_str(&line).unwrap())
        .collect();
    let record = logged
        .iter()
        .find(|record| record["event"] == "reading_confirmed")
        .expect("the reading is logged");
    assert_eq!(record["reading"]["header_row"], 2);
}

#[test]
fn a_different_delimiter_alone_does_not_send_a_taken_over_column_back() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project(directory.path());
    write(directory.path(), "artikel.csv", ARTICLES);
    let source = workspace
        .open_csv(&directory.path().join("artikel.csv"), &Default::default())
        .unwrap();
    let mut made_for_commas = column_recipe("Bezeichnung", "RAM_GB", r"(\d+)GB");
    made_for_commas.input.delimiter = ',';
    made_for_commas.save(&workspace.recipe_path("a")).unwrap();
    let mut checklist = Checklist::default();
    checked_file(&mut checklist, "januar.csv", ARTICLES, None);
    let plan = FilePlan::of(checklist.file("januar.csv").unwrap(), &workspace).unwrap();

    let report = workspace
        .dry_run(&[made_for_commas.clone()], &source)
        .unwrap();
    let warnings = &report.recipes[0].warnings;
    assert!(matches!(
        warnings[..],
        [Warning::DialectMismatch {
            file_delimiter: ';',
            recipe_delimiter: ',',
            ..
        }]
    ));
    assert!(
        plan.columns_with_warnings(&workspace, &source)
            .unwrap()
            .is_empty()
    );

    let mut too_narrow = made_for_commas;
    if let Some(Step::ExtractValue(extraction)) = too_narrow.steps.values_mut().next() {
        extraction.range = Some(ValueRange::between(1.0, 10.0));
    }
    too_narrow.save(&workspace.recipe_path("a")).unwrap();
    let plan = FilePlan::of(checklist.file("januar.csv").unwrap(), &workspace).unwrap();
    assert_eq!(
        plan.columns_with_warnings(&workspace, &source).unwrap(),
        ["Bezeichnung"]
    );
}

#[test]
fn a_report_lists_its_warnings_with_kind_figures_and_message() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project(directory.path());
    write(directory.path(), "artikel.csv", ARTICLES);
    let source = workspace
        .open_csv(&directory.path().join("artikel.csv"), &Default::default())
        .unwrap();
    let mut recipe = column_recipe("Bezeichnung", "RAM_GB", r"(\d+)GB");
    recipe.input.delimiter = ',';
    let output = directory.path().join("out.csv");
    let report = workspace
        .apply(&[recipe], &source, &output, &workspace.apply_options())
        .unwrap();
    assert_eq!(report.report_version, REPORT_VERSION);
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(Workspace::report_path(&output)).unwrap())
            .unwrap();
    assert_eq!(saved["report_version"], REPORT_VERSION);
    let warning = &saved["warnings"][0];
    assert_eq!(warning["kind"], "dialect_mismatch");
    assert_eq!(warning["file_delimiter"], ";");
    assert!(
        warning["message"]
            .as_str()
            .unwrap()
            .contains("delimiter or encoding")
    );
}

#[test]
fn a_kept_column_whose_shapes_changed_goes_back_to_a_person() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = project(directory.path());
    column_recipe("Bezeichnung", "RAM_GB", r"(\d+)GB")
        .save(&workspace.recipe_path("a"))
        .unwrap();
    let numbers = ["1".to_string(), "2".to_string()];
    let expected = ShapeTally::of(&numbers).common_shapes();
    let mut checklist = Checklist::default();
    checked_file(&mut checklist, "januar.csv", ARTICLES, None);
    checklist.set_verdict(
        "januar.csv",
        "Nummer",
        Some(ColumnVerdict::keep_expecting(expected)),
    );
    let plan = FilePlan::of(checklist.file("januar.csv").unwrap(), &workspace).unwrap();

    write(directory.path(), "februar.csv", ARTICLES);
    let same = workspace
        .open_csv(&directory.path().join("februar.csv"), &Default::default())
        .unwrap();
    assert!(
        plan.columns_to_review(&workspace, &same)
            .unwrap()
            .is_empty()
    );

    let renumbered = ARTICLES
        .replace("1;Intel", "A-17;Intel")
        .replace("2;AMD", "B-22;AMD");
    write(directory.path(), "maerz.csv", &renumbered);
    let changed = workspace
        .open_csv(&directory.path().join("maerz.csv"), &Default::default())
        .unwrap();
    let reviews = plan.columns_to_review(&workspace, &changed).unwrap();
    assert_eq!(reviews.len(), 1);
    assert_eq!(reviews[0].column, "Nummer");
    assert!(matches!(
        &reviews[0].warnings[..],
        [Warning::UnexpectedShapes { column, rows: 2, shapes }]
            if column == "Nummer" && shapes.len() == 1
    ));
    assert!(reviews[0].warnings[0].needs_review());
}
