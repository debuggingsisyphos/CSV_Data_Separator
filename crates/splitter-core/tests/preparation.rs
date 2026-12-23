mod support;

use splitter_core::{
    AcceptedFile, ApplyJob, ApplyOptions, CellPosition, CharacterInventory, ColumnScope,
    ColumnVerdict, CsvSource, FindingKind, HiddenCharacter, NormalizeOp, Preparation,
    PreparationRule, Project, REPORT_VERSION, ReadingDoubt, ReadingFinding, ReadingSettings,
    Recipe, Remedy, RowNumber, TextEncoding, Workspace,
};
use std::collections::BTreeMap;
use support::{SEMICOLON, demo_path, windows_1252};

const NBSP: char = '\u{A0}';
const ZERO_WIDTH_SPACE: char = '\u{200B}';
const PRODUCTS: &str = "Nummer;Bezeichnung;Hersteller\n\
    A-1;Monitor\u{A0}27 ®;Dell\n\
    A-2;Kabel 2 m;n/a\n\
    A-3;Maus\u{200B} kabellos;Logitech n/a\n";

fn read(text: &str, reading: &ReadingSettings) -> CsvSource {
    CsvSource::from_bytes("artikel.csv", text.as_bytes(), SEMICOLON, reading).expect("readable")
}

fn rule(toml: &str) -> PreparationRule {
    toml_edit::de::from_str(toml).expect("a valid rule")
}

fn reading_with(rules: &[&str]) -> ReadingSettings {
    rules
        .iter()
        .fold(ReadingSettings::default(), |reading, text| {
            reading.with_rule(rule(text))
        })
}

const PLACEHOLDER_IN_HERSTELLER: &str =
    "op = \"replace\"\nfrom = \"n/a\"\nto = \"\"\nwhole_cell = true\ncolumns = [\"Hersteller\"]";

fn options() -> ApplyOptions {
    ApplyOptions {
        status_column: false,
        byte_order_mark: false,
        drift_tolerance: 0.05,
    }
}

#[test]
fn the_rules_prepare_the_cells_for_every_layer_and_the_output() {
    let reading = reading_with(&["op = \"non_breaking_spaces\"", PLACEHOLDER_IN_HERSTELLER]);
    let source = read(PRODUCTS, &reading);

    assert_eq!(
        source.column_values("Hersteller").unwrap(),
        ["Dell", "", "Logitech n/a"]
    );
    assert_eq!(
        source.column_values("Bezeichnung").unwrap()[0],
        "Monitor 27 ®"
    );
    let as_read = source.records_as_read().next().unwrap().unwrap();
    assert_eq!(as_read.fields[1], format!("Monitor{NBSP}27 ®"));

    let mut output = Vec::new();
    let report = ApplyJob::for_plan(Vec::new(), &source)
        .unwrap()
        .run(&mut output, &options())
        .unwrap();
    let written = String::from_utf8(output).unwrap();
    assert!(written.contains("A-1;Monitor 27 ®;Dell"), "{written}");
    assert!(written.contains("A-2;Kabel 2 m;\n"), "{written}");
    assert_eq!(report.report_version, REPORT_VERSION);
    assert_eq!(report.rows, 3);
    let counts: Vec<&BTreeMap<String, usize>> = report
        .reading
        .rules
        .iter()
        .map(|rule| &rule.cells_changed)
        .collect();
    assert_eq!(counts[0], &BTreeMap::from([("Bezeichnung".to_string(), 1)]));
    assert_eq!(counts[1], &BTreeMap::from([("Hersteller".to_string(), 1)]));
}

#[test]
fn a_rule_reaches_only_the_columns_of_its_scope() {
    let all_but = rule("op = \"uppercase\"\nexcept = [\"Nummer\"]");
    let only = rule("op = \"lowercase\"\ncolumns = [\"Nummer\"]");
    assert_eq!(
        all_but.scope,
        ColumnScope::AllColumns {
            except: vec!["Nummer".into()]
        }
    );
    let source = read(
        PRODUCTS,
        &reading_with(&[]).with_rule(all_but).with_rule(only),
    );

    assert_eq!(source.column_values("Nummer").unwrap()[0], "a-1");
    assert_eq!(source.column_values("Hersteller").unwrap()[0], "DELL");
}

#[test]
fn whole_cell_rules_leave_longer_values_alone() {
    let columns = vec!["Wert".to_string()];
    let rules = [rule(
        "op = \"regex_replace\"\npattern = '-|n/?a'\nwith = \"\"\nwhole_cell = true",
    )];
    let preparation = Preparation::for_columns(&rules, &columns).unwrap();
    let prepared = |cell: &str| preparation.prepared(vec![cell.to_string()]).remove(0);

    assert_eq!(prepared("-"), "");
    assert_eq!(prepared("n/a"), "");
    assert_eq!(prepared("na"), "");
    assert_eq!(prepared("A-1"), "A-1");
    assert_eq!(prepared("n/a!"), "n/a!");
}

#[test]
fn ready_made_rules_repair_hidden_characters_and_spaces() {
    let columns = vec!["Wert".to_string()];
    let prepared = |op: NormalizeOp, cell: &str| {
        let rules = [PreparationRule::for_all_columns(op)];
        let preparation = Preparation::for_columns(&rules, &columns).unwrap();
        preparation.prepared(vec![cell.to_string()]).remove(0)
    };

    assert_eq!(
        prepared(NormalizeOp::NonBreakingSpaces, "27\u{A0}Zoll\u{202F}x"),
        "27 Zoll x"
    );
    assert_eq!(
        prepared(
            NormalizeOp::InvisibleCharacters,
            "Ka\u{AD}bel\u{200B}\u{FEFF}"
        ),
        "Kabel"
    );
    assert_eq!(
        prepared(NormalizeOp::ControlCharacters, "a\u{7}b\tc\nd"),
        "ab\tc\nd"
    );
    assert_eq!(
        prepared(NormalizeOp::CollapseSpaces, "  Kabel   2 m \n"),
        "Kabel 2 m"
    );
    assert_eq!(
        NormalizeOp::ready_made("collapse-spaces").unwrap(),
        NormalizeOp::CollapseSpaces
    );
    assert!(NormalizeOp::ready_made("replace").is_err());
}

#[test]
fn the_change_index_knows_each_changed_cell_without_its_value() {
    let reading = reading_with(&["op = \"non_breaking_spaces\"", PLACEHOLDER_IN_HERSTELLER]);
    let source = read(PRODUCTS, &reading);
    let changes = source.changes().unwrap();

    assert_eq!(changes.rules(), 2);
    assert_eq!(
        changes.cells_changed_by(0),
        [CellPosition { row: 0, column: 1 }]
    );
    assert_eq!(
        changes.changed_cells(),
        [
            CellPosition { row: 0, column: 1 },
            CellPosition { row: 1, column: 2 }
        ]
    );
    assert!(
        read(PRODUCTS, &ReadingSettings::default())
            .changes()
            .unwrap()
            .is_empty()
    );
}

fn finding(findings: &[ReadingFinding], kind: FindingKind) -> &ReadingFinding {
    findings
        .iter()
        .find(|finding| finding.kind == kind)
        .unwrap_or_else(|| panic!("{kind:?} among {findings:?}"))
}

#[test]
fn hidden_characters_and_extra_spaces_are_found_with_a_rule_that_repairs_them() {
    let text = "Nummer;Bezeichnung\nA-1;Monitor\u{A0}27\nA-2; Kabel\u{200B}\nA-3;Maus\u{7}  rot\n";
    let source = read(text, &ReadingSettings::default());
    let findings = ReadingFinding::all_in(&source).unwrap();

    let spaces = finding(
        &findings,
        FindingKind::Hidden(HiddenCharacter::NonBreakingSpace),
    );
    assert_eq!(spaces.rows.rows, 1);
    assert_eq!(spaces.rows.examples, ["line 2, Bezeichnung"]);
    assert_eq!(
        spaces.remedy,
        Some(Remedy::Rule(NormalizeOp::NonBreakingSpaces))
    );
    finding(&findings, FindingKind::Hidden(HiddenCharacter::Invisible));
    finding(&findings, FindingKind::Hidden(HiddenCharacter::Control));
    assert_eq!(finding(&findings, FindingKind::ExtraSpaces).rows.rows, 2);

    let repaired = findings
        .iter()
        .filter_map(|finding| finding.remedy.as_ref())
        .fold(ReadingSettings::default(), |reading, remedy| {
            remedy.applied_to(reading)
        });
    assert_eq!(repaired.prepare.len(), 4);
    let source = read(text, &repaired);
    assert_eq!(ReadingFinding::all_in(&source).unwrap(), []);
}

#[test]
fn text_converted_twice_or_read_with_the_wrong_encoding_points_to_the_encoding() {
    let twice = "Name;Ort\nM\u{c3}\u{bc}ller;K\u{c3}\u{b6}ln\n";
    let findings = ReadingFinding::all_in(&read(twice, &ReadingSettings::default())).unwrap();
    assert_eq!(
        finding(&findings, FindingKind::ConvertedTwice).remedy,
        Some(Remedy::Encoding(TextEncoding::Utf8Twice))
    );

    let bytes = windows_1252("Name;Ort\nMüller;Köln\n");
    let as_utf8 = ReadingSettings::default().with_encoding(TextEncoding::Utf8);
    let source = CsvSource::from_bytes("alt.csv", bytes, SEMICOLON, &as_utf8).unwrap();
    let findings = ReadingFinding::all_in(&source).unwrap();
    assert_eq!(
        finding(&findings, FindingKind::UnreadableCharacters).remedy,
        Some(Remedy::Encoding(TextEncoding::Windows1252))
    );
}

#[test]
fn a_quote_that_never_closes_is_found_on_its_line() {
    let text = "Nummer;Bezeichnung;Preis\n1;\"Monitor 27;199\n2;Kabel;9\n3;Maus;19\n";
    let source = read(text, &ReadingSettings::default());
    let findings = ReadingFinding::all_in(&source).unwrap();

    let quote = finding(&findings, FindingKind::QuoteNotClosed);
    assert_eq!(quote.rows.examples, ["line 2"]);
    assert_eq!(quote.remedy, Some(Remedy::QuotesAsText));
    assert!(quote.advice().is_some());
    let as_text = quote
        .remedy
        .as_ref()
        .unwrap()
        .applied_to(ReadingSettings::default());
    let source = read(text, &as_text);
    assert_eq!(source.column_values("Nummer").unwrap(), ["1", "2", "3"]);
}

#[test]
fn extra_fields_a_repeated_header_and_kept_empty_rows_are_found() {
    let text = "Nummer;Name\n1;a\n2;b;c\n;\nNummer;Name\n3;d\n";
    let keep_empty = ReadingSettings {
        leave_out_empty_rows: false,
        ..ReadingSettings::default()
    };
    let findings = ReadingFinding::all_in(&read(text, &keep_empty)).unwrap();

    let extra = finding(&findings, FindingKind::ExtraFields);
    assert_eq!(
        (extra.rows.examples.as_slice(), &extra.remedy),
        (
            &["line 3".to_string()][..],
            &Some(Remedy::LeaveOutRowsWithExtraFields)
        )
    );
    assert!(extra.advice().is_some());
    assert_eq!(
        finding(&findings, FindingKind::RepeatedHeader)
            .rows
            .examples,
        ["line 5"]
    );
    assert_eq!(
        finding(&findings, FindingKind::EmptyRowsKept).remedy,
        Some(Remedy::LeaveOutEmptyRows)
    );
}

#[test]
fn a_rule_for_a_column_the_file_lacks_is_found() {
    let reading = reading_with(&["op = \"trim\"\ncolumns = [\"Gewicht\"]"]);
    let findings = ReadingFinding::all_in(&read(PRODUCTS, &reading)).unwrap();
    let missing = finding(
        &findings,
        FindingKind::RuleForMissingColumn("Gewicht".into()),
    );
    assert!(missing.to_string().contains("Gewicht"));
}

#[test]
fn the_character_list_counts_unusual_characters_per_column_and_keeps_letters_apart() {
    let text = "Nummer;Bezeichnung;Hersteller\nA-1;Größe ®;ACME®\nA-2;27\u{A0}Zoll;Bär\n";
    let inventory = CharacterInventory::of(&read(text, &ReadingSettings::default())).unwrap();

    let listed = inventory.by_frequency();
    assert_eq!(listed[0].0, '®');
    assert_eq!(listed[0].1.total, 2);
    assert_eq!(
        listed[0].1.by_column,
        BTreeMap::from([("Bezeichnung".into(), 1), ("Hersteller".into(), 1)])
    );
    assert!(inventory.unusual.contains_key(&NBSP));
    assert!(!inventory.unusual.contains_key(&'-'));
    assert_eq!(inventory.letters[&'ö'].total, 1);
    assert_eq!(inventory.letters.len(), 3);
    assert_eq!(CharacterInventory::code_point(NBSP), "U+00A0");
    assert_eq!(CharacterInventory::code_point(ZERO_WIDTH_SPACE), "U+200B");
}

#[test]
fn a_new_reading_sends_only_the_columns_it_changes_back_to_check() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::of_project(Project::init(directory.path()).unwrap());
    let path = directory.path().join("artikel.csv");
    std::fs::write(&path, PRODUCTS).unwrap();
    let mut checklist = workspace.checklist().unwrap();
    for column in ["Nummer", "Bezeichnung", "Hersteller"] {
        checklist.set_verdict("artikel.csv", column, Some(ColumnVerdict::keep()));
    }
    workspace.save_checklist(&checklist).unwrap();

    let reading = reading_with(&["op = \"non_breaking_spaces\""]);
    let source = workspace.open_csv(&path, &reading).unwrap();
    let change = workspace.remember_reading(&path, &source).unwrap();

    assert_eq!(change.changed, ["Bezeichnung"]);
    assert!(change.gone.is_empty());
    let checklist = workspace.checklist().unwrap();
    assert!(checklist.verdict("artikel.csv", "Bezeichnung").is_none());
    assert!(checklist.verdict("artikel.csv", "Nummer").is_some());
    assert_eq!(workspace.reading_of(&path).unwrap(), reading);
    let log = std::fs::read_dir(workspace.project().unwrap().log_dir())
        .unwrap()
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect::<String>();
    let confirmed: serde_json::Value = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|record| record["event"] == "reading_confirmed")
        .unwrap();
    assert_eq!(confirmed["cells_changed"][0]["Bezeichnung"], 1);
    assert_eq!(confirmed["to_check_again"][0], "Bezeichnung");
    assert_eq!(
        confirmed["reading"]["prepare"][0]["op"],
        "non_breaking_spaces"
    );
}

#[test]
fn rules_are_kept_in_the_checklist_as_written() {
    let reading = reading_with(&[PLACEHOLDER_IN_HERSTELLER]);
    let text = toml_edit::ser::to_string(&reading).unwrap();
    assert!(text.contains("columns = [\"Hersteller\"]"), "{text}");
    let read_back: ReadingSettings = toml_edit::de::from_str(&text).unwrap();
    assert_eq!(read_back, reading);
}

#[test]
fn recipes_without_the_new_fields_are_written_as_before() {
    let op = NormalizeOp::Replace {
        from: ",".into(),
        to: ".".into(),
        whole_cell: false,
    };
    assert_eq!(
        toml_edit::ser::to_string(&op).unwrap(),
        "op = \"replace\"\nfrom = \",\"\nto = \".\"\n"
    );
    let directory = tempfile::tempdir().unwrap();
    let saved = directory.path().join("notebooks.toml");
    Recipe::load(&demo_path("recipes/notebooks.toml"))
        .unwrap()
        .save(&saved)
        .unwrap();
    let text = std::fs::read_to_string(saved).unwrap();
    assert!(
        text.contains("{ op = \"replace\", from = \",\", to = \".\" }"),
        "{text}"
    );
    assert!(!text.contains("whole_cell"), "{text}");
}

const TITLED: &str = "Artikelexport Dezember;;\n\
    Nummer;Bezeichnung;Hersteller\n\
    A-1;Monitor\u{A0}27;Dell\n\
    ;;\n\
    A-2;Kabel;n/a\n";

#[test]
fn the_preview_shows_every_row_with_its_role_also_when_the_header_does_not_read() {
    let unread = splitter_core::ReadingPreview::from_bytes(
        "export.csv",
        TITLED,
        SEMICOLON,
        &ReadingSettings::default(),
    )
    .unwrap();
    assert!(unread.problem().is_some());
    assert!(unread.source().is_none());
    assert_eq!(unread.rows(), 5);
    assert_eq!(unread.role(0), splitter_core::RowRole::Unread);
    assert_eq!(unread.row(1).unwrap()[1].as_read, "Bezeichnung");

    let reading =
        reading_with(&["op = \"non_breaking_spaces\""]).with_header_row("2".parse().unwrap());
    let preview =
        splitter_core::ReadingPreview::from_bytes("export.csv", TITLED, SEMICOLON, &reading)
            .unwrap();
    use splitter_core::RowRole;
    let roles: Vec<RowRole> = (0..preview.rows()).map(|row| preview.role(row)).collect();
    assert_eq!(
        roles,
        [
            RowRole::AboveHeader,
            RowRole::Header,
            RowRole::Data(0),
            RowRole::LeftOut,
            RowRole::Data(1)
        ]
    );
    assert_eq!(preview.row_of_data_row(1), 4);
    assert_eq!(preview.widest_row(), 3);
    let cells = preview.row(2).unwrap();
    assert!(cells[1].is_changed());
    assert_eq!(cells[1].prepared, "Monitor 27");
    assert!(!preview.row(1).unwrap()[1].is_changed());
}

#[test]
fn sorting_the_preview_moves_only_the_data_rows() {
    use splitter_core::{ReadingPreview, SortDirection};
    const TITLE_AND_HEADER: [usize; 2] = [0, 1];
    const LEFT_OUT: usize = 3;
    let reading = ReadingSettings::default().with_header_row("2".parse().unwrap());
    let preview = ReadingPreview::from_bytes("export.csv", TITLED, SEMICOLON, &reading).unwrap();
    let designation = 1;
    for (direction, data_rows) in [
        (SortDirection::Ascending, [4, 2]),
        (SortDirection::Descending, [2, 4]),
    ] {
        let order = preview
            .sorted_by(designation, direction, || true)
            .unwrap()
            .unwrap();
        let expected = [&TITLE_AND_HEADER[..], &data_rows, &[LEFT_OUT]].concat();
        assert_eq!(order.rows(), expected);
    }
}

#[test]
fn a_rule_being_written_counts_the_cells_it_would_change() {
    let source = read(PRODUCTS, &reading_with(&[PLACEHOLDER_IN_HERSTELLER]));
    let candidate = rule("op = \"replace\"\nfrom = \"n/a\"\nto = \"\"");
    assert_eq!(
        source.cells_changed_by(&candidate).unwrap(),
        BTreeMap::from([("Hersteller".to_string(), 1)])
    );
}

#[test]
fn confirming_a_reading_keeps_it_for_the_folder() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::of_project(Project::init(directory.path()).unwrap());
    let path = directory.path().join("artikel.csv");
    std::fs::write(&path, PRODUCTS).unwrap();
    assert!(!workspace.has_confirmed_reading(&path).unwrap());

    let source = workspace
        .open_csv(&path, &ReadingSettings::default())
        .unwrap();
    workspace.confirm_reading(&path, &source).unwrap();

    assert!(workspace.has_confirmed_reading(&path).unwrap());
    let next = directory.path().join("naechste.csv");
    assert!(workspace.has_confirmed_reading(&next).unwrap());
    let checklist = workspace.checklist().unwrap();
    assert!(checklist.folders.contains_key("."));
}

#[test]
fn a_file_passes_layer_1_only_with_a_confirmed_reading_that_fits_it() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = Workspace::of_project(Project::init(directory.path()).unwrap());
    let write = |name: &str, text: &str| {
        let path = directory.path().join(name);
        std::fs::write(&path, text).unwrap();
        let source = workspace
            .open_csv(&path, &ReadingSettings::default())
            .unwrap();
        (path, source)
    };
    let (first, first_source) = write("januar.csv", PRODUCTS);
    let doubt =
        |path: &std::path::Path, source: &CsvSource| workspace.reading_doubt(path, source).unwrap();
    assert_eq!(
        doubt(&first, &first_source),
        Some(ReadingDoubt::NotConfirmed)
    );

    workspace.confirm_reading(&first, &first_source).unwrap();
    let (same, same_source) = write("februar.csv", PRODUCTS);
    assert_eq!(doubt(&same, &same_source), None);
    let (broken, broken_source) = write("maerz.csv", "Nummer;Bezeichnung\nA-1;Kabel;2 m\n");
    assert_eq!(
        doubt(&broken, &broken_source),
        Some(ReadingDoubt::DoesNotFit)
    );

    let mut checklist = workspace.checklist().unwrap();
    for column in first_source.headers() {
        checklist.set_verdict("januar.csv", column, Some(ColumnVerdict::keep()));
    }
    let accepted = AcceptedFile::of(&first_source, 3, None).unwrap();
    checklist.accept("januar.csv", accepted);
    workspace.save_checklist(&checklist).unwrap();
    let (other, other_source) = write("april.csv", "Kunde;Ort\nMeier;Kiel\n");
    assert_eq!(
        doubt(&other, &other_source),
        Some(ReadingDoubt::OtherColumns)
    );
    assert_eq!(doubt(&same, &same_source), None);
}

#[test]
fn a_title_without_delimiters_points_to_the_header_row_further_down() {
    let titled = "Artikelexport Dezember\n\nNummer;Bezeichnung;Preis\nA-1;Kabel;9,90\n";
    let source = read(titled, &ReadingSettings::default());
    let findings = ReadingFinding::all_in(&source).unwrap();
    let extra = finding(&findings, FindingKind::ExtraFields);
    assert_eq!(
        extra.remedy,
        Some(Remedy::HeaderRow(RowNumber::at_index(1)))
    );

    let repaired = extra
        .remedy
        .as_ref()
        .unwrap()
        .applied_to(ReadingSettings::default());
    let findings = ReadingFinding::all_in(&read(titled, &repaired)).unwrap();
    assert!(findings.is_empty());
}

#[test]
fn a_count_no_longer_wanted_stops_and_gives_nothing() {
    let source = read(PRODUCTS, &reading_with(&[PLACEHOLDER_IN_HERSTELLER]));
    let candidate = rule("op = \"replace\"\nfrom = \"n/a\"\nto = \"\"");
    assert_eq!(
        source.cells_changed_while(&candidate, || false).unwrap(),
        None
    );
    assert_eq!(
        source.cells_changed_while(&candidate, || true).unwrap(),
        Some(source.cells_changed_by(&candidate).unwrap())
    );
}
