use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const SUCCESS: i32 = 0;
const FAILURE: i32 = 1;
const WARNINGS: i32 = 2;

fn demo(file_name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/demo")
        .join(file_name)
}

fn splitter() -> Command {
    Command::new(env!("CARGO_BIN_EXE_splitter"))
}

trait Run {
    fn run_with_input(&mut self, input: &str) -> Finished;

    fn run(&mut self) -> Finished {
        self.run_with_input("")
    }
}

impl Run for Command {
    fn run_with_input(&mut self, input: &str) -> Finished {
        let mut child = self
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("splitter starts");
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let written = stdin.write_all(input.as_bytes());
        let exited_before_reading =
            matches!(&written, Err(error) if error.kind() == ErrorKind::BrokenPipe);
        assert!(
            written.is_ok() || exited_before_reading,
            "the input is written: {written:?}"
        );
        drop(stdin);
        Finished(child.wait_with_output().expect("splitter finishes"))
    }
}

struct Finished(Output);

impl Finished {
    fn code(self, expected: i32) -> Self {
        let stderr = String::from_utf8_lossy(&self.0.stderr);
        assert_eq!(self.0.status.code(), Some(expected), "stderr:\n{stderr}");
        self
    }

    fn success(self) -> Self {
        self.code(SUCCESS)
    }

    fn stdout_contains(self, text: &str) -> Self {
        let stdout = String::from_utf8_lossy(&self.0.stdout);
        assert!(stdout.contains(text), "stdout lacks {text:?}:\n{stdout}");
        self
    }

    fn stderr_contains(self, text: &str) -> Self {
        let stderr = String::from_utf8_lossy(&self.0.stderr);
        assert!(stderr.contains(text), "stderr lacks {text:?}:\n{stderr}");
        self
    }
}

#[test]
fn inspect_shows_dialect_columns_and_sample_values() {
    splitter()
        .arg("inspect")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Bezeichnung"])
        .run()
        .success()
        .stdout_contains("utf-8")
        .stdout_contains("Bezeichnung")
        .stdout_contains("GHz")
        .stdout_contains("learned units: ghz");
}

#[test]
fn inspect_reports_unknown_column_as_error() {
    splitter()
        .arg("inspect")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Nope"])
        .run()
        .code(FAILURE)
        .stderr_contains("Nope");
}

#[test]
fn profile_lines_up_the_shape_counts_and_names_the_rule_of_each_suggestion() {
    let finished = splitter()
        .arg("profile")
        .arg(demo("notebooks_de.csv"))
        .args(["--column", "Bezeichnung"])
        .run()
        .success()
        .stdout_contains("most values pack several parts");
    let stdout = String::from_utf8_lossy(&finished.0.stdout);
    let count_columns: Vec<usize> = stdout
        .lines()
        .skip_while(|line| !line.ends_with("Shapes"))
        .skip(1)
        .take_while(|line| !line.is_empty())
        .map(|line| line.rfind("  ").expect("a gap before the share"))
        .collect();
    assert!(!count_columns.is_empty(), "no shapes listed:\n{stdout}");
    assert!(
        count_columns.windows(2).all(|pair| pair[0] == pair[1]),
        "the counts do not line up:\n{stdout}"
    );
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
        .run()
        .success()
        .stdout_contains("RAM_GB");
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
        .run()
        .code(WARNINGS)
        .stdout_contains("out_of_range");
}

#[test]
fn apply_refuses_to_write_over_its_input() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("notebooks.csv");
    std::fs::copy(demo("notebooks_de.csv"), &input).unwrap();
    let before = std::fs::read(&input).unwrap();
    splitter()
        .current_dir(directory.path())
        .arg("apply")
        .arg(&input)
        .arg("--recipe")
        .arg(demo("recipes/notebooks.toml"))
        .arg("--out")
        .arg(directory.path().join(".").join("notebooks.csv"))
        .run()
        .code(FAILURE)
        .stderr_contains("output_is_input");
    assert_eq!(std::fs::read(&input).unwrap(), before);
}

#[test]
fn rows_with_extra_fields_make_strict_apply_signal_warnings() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("ragged.csv");
    std::fs::write(
        &input,
        "Id;Bez;Preis\n1;Intel Core i5, 16GB;100\n2;Intel Core i7, 16GB;200;EXTRA\n3;AMD Ryzen, 8GB\n",
    )
    .unwrap();
    let recipe = directory.path().join("ragged.toml");
    std::fs::write(
        &recipe,
        "format_version = 1\nengine_version = \"0.1.0\"\nid = \"rcp_ragged\"\nname = \"ragged\"\ncreated = \"2026-12-17T00:00:00Z\"\norder = []\n\n[input]\ncolumn = \"Bez\"\ndelimiter = \";\"\nencoding = \"utf-8\"\n\n[output]\nresidual_column = \"Rest\"\n",
    )
    .unwrap();
    splitter()
        .current_dir(directory.path())
        .arg("inspect")
        .arg(&input)
        .run()
        .success()
        .stdout_contains("more fields than the header")
        .stdout_contains("Short rows");
    splitter()
        .current_dir(directory.path())
        .arg("apply")
        .arg(&input)
        .arg("--recipe")
        .arg(&recipe)
        .arg("--out")
        .arg(directory.path().join("out.csv"))
        .arg("--strict")
        .run()
        .code(WARNINGS)
        .stdout_contains("more fields than the header");
}

#[test]
fn excel_unicode_text_is_read_and_written_as_utf8() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("unicode.txt");
    let text = "Id\tBez\r\n1\tKühler Größe M, 16GB\r\n";
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(&input, bytes).unwrap();
    splitter()
        .current_dir(directory.path())
        .arg("inspect")
        .arg(&input)
        .run()
        .success()
        .stdout_contains("utf-16le");
    let recipe = directory.path().join("unicode.toml");
    std::fs::write(
        &recipe,
        "format_version = 1\nengine_version = \"0.1.0\"\nid = \"rcp_unicode\"\nname = \"unicode\"\ncreated = \"2026-12-17T00:00:00Z\"\norder = []\n\n[input]\ncolumn = \"Bez\"\ndelimiter = \"\\t\"\nencoding = \"utf-16le\"\n\n[output]\nresidual_column = \"Rest\"\n",
    )
    .unwrap();
    let output = directory.path().join("out.csv");
    splitter()
        .current_dir(directory.path())
        .arg("apply")
        .arg(&input)
        .arg("--recipe")
        .arg(&recipe)
        .arg("--out")
        .arg(&output)
        .arg("--strict")
        .run()
        .success();
    let written = std::fs::read(&output).unwrap();
    assert!(
        String::from_utf8(written)
            .unwrap()
            .contains("Kühler Größe M, 16GB")
    );
}

#[test]
fn apply_takes_one_recipe_per_column() {
    let directory = tempfile::tempdir().unwrap();
    let recipe = demo("recipes/notebooks.toml");
    splitter()
        .current_dir(directory.path())
        .arg("apply")
        .arg(demo("notebooks_de.csv"))
        .arg("--recipe")
        .arg(&recipe)
        .arg("--recipe")
        .arg(&recipe)
        .run()
        .code(FAILURE)
        .stderr_contains("two recipes split the column 'Bezeichnung'");
}

fn initialized_project() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    splitter().arg("init").arg(directory.path()).run().success();
    directory
}

fn review(project: &std::path::Path, script: &str) -> Finished {
    splitter()
        .current_dir(project)
        .arg("review")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Bezeichnung", "--key-column", "Artikelnummer"])
        .args(["--name", "cpus"])
        .run_with_input(script)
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
        .stdout_contains("[number] C")
        .stdout_contains("Recipe saved");
    let recipe = std::fs::read_to_string(project.path().join("recipes/cpus.toml")).unwrap();
    assert!(recipe.contains("name = \"Kerne\""));
    assert!(recipe.contains("[declined."));
    let logs: Vec<_> = std::fs::read_dir(project.path().join("log"))
        .unwrap()
        .collect();
    assert_eq!(logs.len(), 1);

    review(project.path(), "u\nq\n")
        .success()
        .stdout_contains("Proposal");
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
        .run()
        .success()
        .stdout_contains("Kerne");
    let outputs: Vec<_> = std::fs::read_dir(project.path().join("out"))
        .unwrap()
        .collect();
    assert_eq!(outputs.len(), 2, "the output and its report");
}

#[test]
fn an_empty_answer_accepts_the_suggested_column_name() {
    let project = initialized_project();
    review(project.path(), "a\n\nq\n").success();
    let recipe = std::fs::read_to_string(project.path().join("recipes/cpus.toml")).unwrap();
    assert!(recipe.contains("name = \"C\""), "{recipe}");
}

#[test]
fn review_outside_a_project_needs_an_explicit_recipe_path() {
    let directory = tempfile::tempdir().unwrap();
    splitter()
        .current_dir(directory.path())
        .arg("review")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Bezeichnung"])
        .run_with_input("q\n")
        .code(FAILURE)
        .stderr_contains("splitter init");
    splitter()
        .current_dir(directory.path())
        .arg("review")
        .arg(demo("processors_de.csv"))
        .args(["--column", "Bezeichnung", "--recipe", "cpus.toml"])
        .run_with_input("a\nKerne\nq\n")
        .success()
        .stdout_contains("no decision log");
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
        .run()
        .success()
        .stdout_contains("Row accuracy: 100.0 %");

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
        .run()
        .code(FAILURE)
        .stdout_contains("RAM_GB")
        .stdout_contains("Mismatches");
}

const NOTEBOOK_CHECKS: &str = r#"format_version = 1

[files."januar.csv".columns.Artikelnummer]
verdict = "keep"

[files."januar.csv".columns.Bezeichnung]
verdict = "split"
recipe = "recipes/notebooks.toml"
done = true

[files."januar.csv".accepted]
sha256 = "SHA256"
rows = 1
output = "out/januar_split.csv"
"#;

/// A project with januar.csv accepted, split by the notebook recipe, plus the given files.
fn folder_with_accepted_file(more: &[(&str, &str)]) -> tempfile::TempDir {
    let project = initialized_project();
    let root = project.path();
    let notebooks = std::fs::read(demo("notebooks_de.csv")).unwrap();
    std::fs::write(root.join("januar.csv"), &notebooks).unwrap();
    std::fs::copy(
        demo("recipes/notebooks.toml"),
        root.join("recipes/notebooks.toml"),
    )
    .unwrap();
    let sha256 = splitter_core::ContentHash::of(&notebooks);
    let checks = NOTEBOOK_CHECKS.replace("SHA256", sha256.as_str());
    std::fs::write(root.join("checks.toml"), checks).unwrap();
    for (name, text) in more {
        std::fs::write(root.join(name), text).unwrap();
    }
    project
}

#[test]
fn check_tells_which_files_of_a_folder_need_a_person() {
    let notebooks = std::fs::read_to_string(demo("notebooks_de.csv")).unwrap();
    let project = folder_with_accepted_file(&[
        ("februar.csv", &notebooks),
        ("maerz.csv", "Nummer;Preis\n1;2,50\n"),
    ]);
    splitter()
        .arg("check")
        .arg(project.path())
        .run()
        .code(FAILURE)
        .stdout_contains("1 of 3")
        .stdout_contains("ready to accept: the recipes of januar.csv ran without warnings")
        .stdout_contains("new columns");

    std::fs::remove_file(project.path().join("februar.csv")).unwrap();
    std::fs::remove_file(project.path().join("maerz.csv")).unwrap();
    splitter()
        .arg("check")
        .arg(project.path())
        .run()
        .success()
        .stdout_contains("accepted");
}

#[test]
fn check_names_the_files_their_reading_does_not_fit() {
    let project = folder_with_accepted_file(&[
        (
            "februar.csv",
            "Bestandsliste Februar;;\n;;\nNummer;Preis;Lager\n1;2,50;A\n",
        ),
        ("maerz.csv", "Nummer;Preis\n1;2,50\n2;3;50\n"),
    ]);
    splitter()
        .arg("check")
        .arg(project.path())
        .run()
        .code(FAILURE)
        .stdout_contains("cannot be read")
        .stdout_contains("the reading does not fit")
        .stdout_contains("more fields than the header");
}

#[test]
fn apply_on_a_folder_writes_the_accepted_files_again() {
    let project = folder_with_accepted_file(&[("februar.csv", "Nummer\n1\n")]);
    splitter()
        .arg("apply")
        .arg(project.path())
        .arg("--strict")
        .run()
        .success()
        .stdout_contains("rows written to")
        .stdout_contains("skipped, not accepted (new)");
    let written = std::fs::read_to_string(project.path().join("out/januar_split.csv")).unwrap();
    assert!(written.contains("RAM_GB"));
    splitter()
        .arg("apply")
        .arg(project.path())
        .arg("--recipe")
        .arg(demo("recipes/notebooks.toml"))
        .run()
        .code(FAILURE)
        .stderr_contains("--recipe and --out are for a single file");
}

#[test]
fn a_folder_is_checked_inside_a_project() {
    let directory = tempfile::tempdir().unwrap();
    splitter()
        .arg("check")
        .arg(directory.path())
        .run()
        .code(FAILURE)
        .stderr_contains("splitter init");
}

#[test]
fn checking_a_folder_outside_a_project_says_how_to_create_one() {
    let directory = tempfile::tempdir().unwrap();
    splitter()
        .arg("check")
        .arg(directory.path())
        .run()
        .code(FAILURE)
        .stderr_contains("error[no_project]")
        .stderr_contains("splitter init");
}

#[test]
fn text_converted_twice_is_warned_about_with_the_repairing_encoding() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("twice.csv");
    std::fs::write(&file, "Artikel;Bezeichnung\nA1;GrÃ¶ÃŸe M\n").unwrap();
    splitter()
        .arg("inspect")
        .arg(&file)
        .run()
        .success()
        .stderr_contains("warning[garbled_text]")
        .stderr_contains("utf-8-twice");
}

const TITLED_EXPORT: &str = "Artikelexport Dezember;;\nStand: 17.12.2026;;\nArtikel;Bezeichnung;Preis\nA1;Monitor 27\";199\n";

#[test]
fn a_title_above_the_header_is_proposed_and_read_with_the_header_row() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("export.csv");
    std::fs::write(&file, TITLED_EXPORT).unwrap();
    splitter()
        .arg("inspect")
        .arg(&file)
        .run()
        .code(FAILURE)
        .stderr_contains("error[title_above_header]")
        .stderr_contains("--header-row 3");
    splitter()
        .arg("inspect")
        .arg(&file)
        .args(["--header-row", "3"])
        .run()
        .success()
        .stdout_contains("2 rows above the header")
        .stdout_contains("Bezeichnung");
}

#[test]
fn a_project_reads_a_file_as_its_checklist_says() {
    let project = initialized_project();
    let root = project.path();
    std::fs::write(root.join("export.csv"), TITLED_EXPORT).unwrap();
    std::fs::write(
        root.join("checks.toml"),
        "format_version = 1\n\n[files.\"export.csv\".reading]\nheader_row = 3\n",
    )
    .unwrap();
    splitter()
        .current_dir(root)
        .arg("inspect")
        .arg("export.csv")
        .run()
        .success()
        .stdout_contains("2 rows above the header");
}

const SPACED_EXPORT: &str = "Nummer;Bezeichnung;Hersteller\n\
    A-1;Monitor\u{A0}27;Dell\n\
    A-2;Kabel  2 m;n/a\n";

#[test]
fn inspect_names_what_looks_off_with_the_rule_that_repairs_it() {
    let project = initialized_project();
    let root = project.path();
    std::fs::write(root.join("export.csv"), SPACED_EXPORT).unwrap();
    splitter()
        .current_dir(root)
        .arg("inspect")
        .arg("export.csv")
        .run()
        .success()
        .stdout_contains("1 cell holds non-breaking spaces")
        .stdout_contains("--prepare non-breaking-spaces")
        .stdout_contains("U+00A0");
    splitter()
        .current_dir(root)
        .args(["inspect", "export.csv", "--prepare", "non-breaking-spaces"])
        .run()
        .success()
        .stdout_contains("non-breaking spaces become spaces, all columns: Bezeichnung 1");
}

#[test]
fn a_file_is_written_as_read_and_prepared_without_a_recipe() {
    let project = initialized_project();
    let root = project.path();
    std::fs::write(root.join("export.csv"), SPACED_EXPORT).unwrap();
    std::fs::write(
        root.join("checks.toml"),
        "format_version = 1\n\n[[files.\"export.csv\".reading.prepare]]\n\
         op = \"replace\"\nfrom = \"n/a\"\nto = \"\"\nwhole_cell = true\ncolumns = [\"Hersteller\"]\n",
    )
    .unwrap();
    splitter()
        .current_dir(root)
        .args(["apply", "export.csv", "--prepare", "collapse-spaces"])
        .run()
        .code(FAILURE)
        .stderr_contains("--out");
    splitter()
        .current_dir(root)
        .args([
            "apply",
            "export.csv",
            "--prepare",
            "collapse-spaces",
            "--out",
            "clean.csv",
        ])
        .run()
        .success()
        .stdout_contains("Hersteller 1");
    let written = std::fs::read_to_string(root.join("clean.csv")).unwrap();
    assert_eq!(
        written,
        "Nummer;Bezeichnung;Hersteller\nA-1;Monitor 27;Dell\nA-2;Kabel 2 m;\n"
    );
}
