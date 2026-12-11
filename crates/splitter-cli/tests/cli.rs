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
