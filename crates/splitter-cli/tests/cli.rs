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
        .stdout(contains("GHz"));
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
