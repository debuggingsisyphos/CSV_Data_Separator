use assert_cmd::Command;
use predicates::str::contains;
use std::path::PathBuf;

fn demo(file_name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/demo")
        .join(file_name)
}

fn splitter() -> Command {
    Command::cargo_bin("splitter").expect("binary is built")
}

#[test]
fn inspect_shows_dialect_columns_and_sample_values() {
    splitter()
        .arg("inspect")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Bezeichnung"])
        .assert()
        .success()
        .stdout(contains("utf-8"))
        .stdout(contains("Bezeichnung"))
        .stdout(contains("GHz"))
        .stdout(contains("learned units: ghz"));
}

#[test]
fn inspect_reports_unknown_column_as_error() {
    splitter()
        .arg("inspect")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Nope"])
        .assert()
        .code(1)
        .stderr(contains("Nope"));
}

#[test]
fn apply_writes_output_and_report_and_strict_mode_signals_warnings() {
    let directory = tempfile::tempdir().unwrap();
    let output = directory.path().join("notebooks.csv");
    splitter()
        .current_dir(directory.path())
        .arg("apply")
        .arg(demo("notebooks_de.csv"))
        .arg("--recipe")
        .arg(demo("recipes/notebooks.toml"))
        .arg("--out")
        .arg(&output)
        .arg("--strict")
        .assert()
        .success()
        .stdout(contains("RAM_GB"));
    let written = std::fs::read_to_string(&output).unwrap();
    assert!(written.starts_with("Artikelnummer;Bezeichnung;Hersteller"));
    assert!(directory.path().join("notebooks.report.json").exists());

    let recipe = std::fs::read_to_string(demo("recipes/notebooks.toml"))
        .unwrap()
        .replace(
            "range = { min = 2, max = 128 }",
            "range = { min = 2, max = 16 }",
        );
    let narrowed = directory.path().join("narrowed.toml");
    std::fs::write(&narrowed, recipe).unwrap();
    splitter()
        .current_dir(directory.path())
        .arg("apply")
        .arg(demo("notebooks_de.csv"))
        .arg("--recipe")
        .arg(&narrowed)
        .arg("--out")
        .arg(&output)
        .arg("--strict")
        .assert()
        .code(2)
        .stdout(contains("out_of_range"));
}

fn initialized_project() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    splitter()
        .arg("init")
        .arg(directory.path())
        .assert()
        .success();
    directory
}

fn review(project: &std::path::Path, script: &str) -> assert_cmd::assert::Assert {
    splitter()
        .current_dir(project)
        .arg("review")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Bezeichnung", "--key-column", "Artikelnummer"])
        .args(["--name", "cpus"])
        .write_stdin(script)
        .assert()
}

#[test]
fn init_creates_the_project_layout() {
    let project = initialized_project();
    for entry in [
        "project.toml",
        "recipes",
        "tests",
        "log",
        "out",
        ".gitignore",
    ] {
        assert!(project.path().join(entry).exists(), "{entry} is missing");
    }
}

#[test]
fn review_saves_the_recipe_and_logs_every_decision() {
    let project = initialized_project();
    review(project.path(), "a\nKerne\nx\nq\n")
        .success()
        .stdout(contains("[number] C"))
        .stdout(contains("Recipe saved"));
    let recipe = std::fs::read_to_string(project.path().join("recipes/cpus.toml")).unwrap();
    assert!(recipe.contains("name = \"Kerne\""));
    assert!(recipe.contains("[declined."));
    let logs: Vec<_> = std::fs::read_dir(project.path().join("log"))
        .unwrap()
        .collect();
    assert_eq!(logs.len(), 1);

    review(project.path(), "u\nq\n")
        .success()
        .stdout(contains("Proposal"));
    let resumed = std::fs::read_to_string(project.path().join("recipes/cpus.toml")).unwrap();
    assert!(
        resumed.contains("[declined."),
        "undo in a resumed session cannot revert decisions of an earlier session"
    );

    splitter()
        .current_dir(project.path())
        .arg("apply")
        .arg(demo("processors_de.csv"))
        .args(["--recipe", "recipes/cpus.toml"])
        .assert()
        .success()
        .stdout(contains("Kerne"));
    let outputs: Vec<_> = std::fs::read_dir(project.path().join("out"))
        .unwrap()
        .collect();
    assert_eq!(outputs.len(), 2, "the output and its report");
}

#[test]
fn review_outside_a_project_needs_an_explicit_recipe_path() {
    let directory = tempfile::tempdir().unwrap();
    splitter()
        .current_dir(directory.path())
        .arg("review")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Bezeichnung"])
        .write_stdin("q\n")
        .assert()
        .code(1)
        .stderr(contains("splitter init"));
    splitter()
        .current_dir(directory.path())
        .arg("review")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Bezeichnung", "--recipe", "cpus.toml"])
        .write_stdin("a\nKerne\nq\n")
        .assert()
        .success()
        .stdout(contains("no decision log"));
    assert!(directory.path().join("cpus.toml").exists());
}

#[test]
fn test_compares_with_the_gold_file_and_fails_below_the_minimum() {
    splitter()
        .arg("test")
        .arg("--recipe")
        .arg(demo("recipes/notebooks.toml"))
        .arg("--gold")
        .arg(demo("notebooks_de.gold.csv"))
        .assert()
        .success()
        .stdout(contains("Row accuracy: 100.0 %"));

    let directory = tempfile::tempdir().unwrap();
    let recipe = std::fs::read_to_string(demo("recipes/notebooks.toml"))
        .unwrap()
        .replace(
            "range = { min = 2, max = 128 }",
            "range = { min = 2, max = 16 }",
        );
    let narrowed = directory.path().join("narrowed.toml");
    std::fs::write(&narrowed, recipe).unwrap();
    splitter()
        .arg("test")
        .arg("--recipe")
        .arg(&narrowed)
        .arg("--gold")
        .arg(demo("notebooks_de.gold.csv"))
        .args(["--min-row-accuracy", "0.99"])
        .assert()
        .code(1)
        .stdout(contains("RAM_GB"))
        .stdout(contains("Mismatches"));
}
