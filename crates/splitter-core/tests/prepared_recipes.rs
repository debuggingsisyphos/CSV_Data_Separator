mod support;

use splitter_core::{
    AcceptedFile, CsvSource, InputSettings, NormalizeOp, PreparationRule, Project, ReadingSettings,
    Recipe, RowNumber, Warning, Workspace,
};
use std::path::{Path, PathBuf};

const COLUMN: &str = "Bezeichnung";
const OTHER_COLUMN: &str = "Hersteller";
const ARTICLES: &str = "Artikelexport\n\
    Nummer;Bezeichnung;Hersteller\n\
    A-1;Monitor  27 Zoll;Dell\n\
    A-2;Kabel 2 m;Hama\n";

fn header_in_row_two() -> ReadingSettings {
    ReadingSettings::default().with_header_row(RowNumber::at_index(1))
}

fn prepared_reading() -> ReadingSettings {
    header_in_row_two()
        .with_rule(PreparationRule::for_column(
            NormalizeOp::CollapseSpaces,
            COLUMN,
        ))
        .with_rule(PreparationRule::for_column(NormalizeOp::Trim, OTHER_COLUMN))
}

fn write(directory: &Path, name: &str, text: &str) -> PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, text).unwrap();
    path
}

fn recipe_made_on(workspace: &Workspace, source: &CsvSource) -> Recipe {
    let input = InputSettings::new(COLUMN, None, source.dialect());
    workspace
        .start_review(source, Recipe::new("bezeichnung", input), None)
        .unwrap()
        .recipe()
        .clone()
}

#[test]
fn a_recipe_remembers_how_its_column_was_read_and_prepared() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let path = write(directory.path(), "artikel.csv", ARTICLES);
    let source = workspace.open_csv(&path, &prepared_reading()).unwrap();

    let recipe = recipe_made_on(&workspace, &source);
    assert_eq!(recipe.input.reading, Some(header_in_row_two()));
    assert_eq!(recipe.input.prepared_with, [NormalizeOp::CollapseSpaces]);

    let reloaded = Recipe::from_toml(&recipe.to_toml(), Path::new("bezeichnung.toml")).unwrap();
    assert_eq!(reloaded.input, recipe.input);
}

#[test]
fn a_recipe_used_without_its_preparation_names_what_is_missing() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let path = write(directory.path(), "artikel.csv", ARTICLES);
    let prepared = workspace.open_csv(&path, &prepared_reading()).unwrap();
    let recipe = recipe_made_on(&workspace, &prepared);
    let missing = |source: &CsvSource| -> Vec<Warning> {
        let report = workspace
            .dry_run(std::slice::from_ref(&recipe), source)
            .unwrap();
        report.recipes[0]
            .warnings
            .iter()
            .filter(|warning| matches!(warning, Warning::MissingPreparation { .. }))
            .cloned()
            .collect()
    };
    assert!(missing(&prepared).is_empty());

    let unprepared = workspace.open_csv(&path, &header_in_row_two()).unwrap();
    assert_eq!(
        missing(&unprepared),
        [Warning::MissingPreparation {
            column: COLUMN.to_string(),
            rules: vec![NormalizeOp::CollapseSpaces],
        }]
    );
    assert!(missing(&unprepared)[0].needs_review());
}

#[test]
fn outside_a_project_files_are_read_as_the_recipes_remember() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::locate(directory.path()).unwrap();
    let path = write(directory.path(), "artikel.csv", ARTICLES);
    let source = workspace.open_csv(&path, &prepared_reading()).unwrap();
    let recipe = recipe_made_on(&workspace, &source);

    let reading = workspace
        .reading_for_recipes(&path, std::slice::from_ref(&recipe))
        .unwrap();
    assert_eq!(reading, header_in_row_two());

    let project = Workspace::of_project(Project::init(directory.path()).unwrap());
    let reading = project
        .reading_for_recipes(&path, std::slice::from_ref(&recipe))
        .unwrap();
    assert_eq!(
        reading,
        ReadingSettings::default(),
        "the project's reading wins"
    );
}

#[test]
fn a_later_file_names_the_characters_the_folders_accepted_files_did_not_have() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::of_project(Project::init(directory.path()).unwrap());
    let reading = ReadingSettings::default();
    let first = write(directory.path(), "januar.csv", "Preis\n9,90 €\n");
    let later = write(directory.path(), "februar.csv", "Preis\n9,90 €\n12 $ ±\n");
    let later_source = workspace.open_csv(&later, &reading).unwrap();
    assert!(
        workspace
            .new_characters(&later, &later_source)
            .unwrap()
            .is_empty(),
        "nothing is new while no accepted file knows its characters"
    );

    let first_source = workspace.open_csv(&first, &reading).unwrap();
    let mut checklist = workspace.checklist().unwrap();
    checklist.accept(
        "januar.csv",
        AcceptedFile::of(&first_source, 1, None).unwrap(),
    );
    workspace.save_checklist(&checklist).unwrap();
    assert_eq!(
        workspace.new_characters(&later, &later_source).unwrap(),
        ['±']
    );
}
