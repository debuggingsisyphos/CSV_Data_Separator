mod support;

use splitter_core::{
    CharacterIssue, ColumnSample, CsvSource, Delimiter, DelimiterOrigin, FindingKind, Fix, NotText,
    ProblemKind, ReadingFinding, ReadingSettings, RecordWidth, Remedy, RowFilter, RowNumber,
    SourceRecord, SplitterError, TextEncoding,
};
use support::generated::{GeneratedRow, GeneratedTable};
use support::{COMMA, SEMICOLON, demo_text, read_as_offered, windows_1252};

fn source(bytes: &[u8], preferred: u8) -> CsvSource {
    CsvSource::from_bytes("test.csv", bytes, preferred, &ReadingSettings::default())
        .expect("valid csv")
}

#[test]
fn detects_windows_1252_and_semicolon_in_german_demo_file() {
    let bytes = windows_1252(&demo_text("processors_de.csv"));
    let source = source(&bytes, COMMA);

    assert_eq!(source.dialect().encoding, TextEncoding::Windows1252);
    assert_eq!(source.dialect().delimiter, SEMICOLON);
    assert_eq!(source.headers(), ["Artikelnummer", "Bezeichnung", "Preis"]);
    let names = source.column_values("Bezeichnung").unwrap();
    assert!(names.iter().any(|name| name.contains("Kühler")));
}

#[test]
fn utf8_with_byte_order_mark_is_decoded_without_it() {
    let mut bytes = TextEncoding::byte_order_mark().to_vec();
    bytes.extend_from_slice("Name;Wert\nä;1\n".as_bytes());
    let source = source(&bytes, COMMA);

    assert_eq!(source.dialect().encoding, TextEncoding::Utf8);
    assert_eq!(source.headers(), ["Name", "Wert"]);
}

/// Excel's "Unicode text" export: UTF-16 little endian with a byte order mark, tab-separated.
fn excel_unicode_text(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

#[test]
fn utf16_with_byte_order_mark_is_read_with_its_umlauts() {
    let text = "Artikelnummer\tBezeichnung\r\n1\tLüfter für Gehäuse, weiß\r\n2\tKühler Größe M\r\n";
    let source = source(&excel_unicode_text(text), SEMICOLON);
    assert_eq!(source.dialect().encoding, TextEncoding::Utf16Le);
    assert_eq!(source.dialect().delimiter, b'\t');
    assert_eq!(source.headers(), ["Artikelnummer", "Bezeichnung"]);
    assert_eq!(
        source.column_values("Bezeichnung").unwrap(),
        ["Lüfter für Gehäuse, weiß", "Kühler Größe M"]
    );

    let mut big_endian = vec![0xFE, 0xFF];
    big_endian.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    let source = self::source(&big_endian, SEMICOLON);
    assert_eq!(source.dialect().encoding, TextEncoding::Utf16Be);
    assert_eq!(
        source.column_values("Bezeichnung").unwrap()[1],
        "Kühler Größe M"
    );
    assert_eq!("utf-16le".parse(), Ok(TextEncoding::Utf16Le));
    assert_eq!(TextEncoding::Utf16Be.label(), "utf-16be");
}

#[test]
fn delimiter_tie_is_broken_by_locale_preference() {
    let text = b"a;b,c\n1;2,3\n";
    assert_eq!(source(text, SEMICOLON).dialect().delimiter, SEMICOLON);
    assert_eq!(source(text, COMMA).dialect().delimiter, COMMA);
}

#[test]
fn commas_inside_unquoted_semicolon_fields_do_not_confuse_detection() {
    let text = "Nr;Bezeichnung\n1;Intel Core i5, 6C/12T, 3,60GHz\n2;AMD Ryzen 5, 3,8 GHz\n";
    assert_eq!(
        source(text.as_bytes(), COMMA).dialect().delimiter,
        SEMICOLON
    );
}

#[test]
fn quoted_fields_with_embedded_quotes_are_read_correctly() {
    let text = demo_text("notebooks_de.csv");
    let source = source(text.as_bytes(), SEMICOLON);
    let names = source.column_values("Bezeichnung").unwrap();
    assert!(
        names[0].contains("14\"") || names[0].contains("15,6\"") || names[0].contains("13,3\"")
    );
}

#[test]
fn overrides_take_precedence_over_detection() {
    let reading = ReadingSettings {
        delimiter: Some(Delimiter::try_from(COMMA).unwrap()),
        ..ReadingSettings::default().with_encoding(TextEncoding::Windows1252)
    };
    let source = CsvSource::from_bytes("x.csv", b"a,b\n1,2\n", SEMICOLON, &reading).unwrap();
    assert_eq!(source.dialect().delimiter, COMMA);
    assert_eq!(source.dialect().encoding, TextEncoding::Windows1252);
}

#[test]
fn duplicate_headers_are_rejected() {
    let result = CsvSource::from_bytes(
        "x.csv",
        b"a;a\n1;2\n",
        SEMICOLON,
        &ReadingSettings::default(),
    );
    assert!(matches!(result, Err(SplitterError::DuplicateHeader(name)) if name == "a"));
}

#[test]
fn empty_columns_without_a_name_are_left_out() {
    let source = source(
        b"ID;;Beschreibung;;\n1;;\"Kabel, 2 m / \"\"Pro\"\"\";;\n2;; Monitor 27\", 4K;;\n",
        COMMA,
    );
    assert_eq!(source.headers(), ["ID", "Beschreibung"]);
    assert_eq!(source.left_out_columns(), 3);
    let records: Vec<Vec<String>> = source.records().map(Result::unwrap).collect();
    assert_eq!(
        records,
        [["1", "Kabel, 2 m / \"Pro\""], ["2", " Monitor 27\", 4K"]]
    );
    assert!(source.profile().unwrap().ragged.is_empty());
}

#[test]
fn one_column_without_a_name_but_with_values_is_read() {
    let source = source(b";Wert\n0;a\n1;b\n", COMMA);
    assert_eq!(source.headers(), ["", "Wert"]);
    assert_eq!(source.column_values("").unwrap(), ["0", "1"]);
}

const TITLED_EXPORT: &[u8] = b"Artikelliste M\xc3\xa4rz;;;;\n;;;;\nID;Beschreibung;Preis;;\n1;\"Kabel, 2 m / \"\"Pro\"\"\";5;;\n2;Monitor 27\", 4K;199;;\n";

#[test]
fn a_title_above_the_header_is_proposed_not_skipped() {
    let error = CsvSource::from_bytes("x.csv", TITLED_EXPORT, COMMA, &ReadingSettings::default())
        .err()
        .expect("the title row cannot be the header");
    let header_row: RowNumber = "3".parse().unwrap();
    assert!(matches!(error, SplitterError::HeaderFurtherDown(row) if row == header_row));
    let problem = error.problem();
    assert_eq!(problem.kind, ProblemKind::TitleAboveHeader);
    assert_eq!(problem.fixes, [Fix::ReadFromHeaderRow(header_row)]);
    assert!(problem.summary.starts_with("rows 1–2 look like a title"));
    assert!(problem.fixes[0].to_string().contains("--header-row 3"));
}

#[test]
fn rows_above_the_named_header_row_are_left_out() {
    let reading = ReadingSettings::default().with_header_row("3".parse().unwrap());
    let source = CsvSource::from_bytes("x.csv", TITLED_EXPORT, COMMA, &reading).unwrap();
    assert_eq!(source.headers(), ["ID", "Beschreibung", "Preis"]);
    assert_eq!(source.rows_above_header(), 2);
    assert_eq!(source.left_out_columns(), 2);
    let records: Vec<Vec<String>> = source.records().map(Result::unwrap).collect();
    assert_eq!(
        records,
        [
            ["1", "Kabel, 2 m / \"Pro\"", "5"],
            ["2", "Monitor 27\", 4K", "199"]
        ]
    );
}

#[test]
fn a_header_with_gaps_is_not_skipped_for_a_fuller_data_row() {
    let result = CsvSource::from_bytes(
        "x.csv",
        b"a;;;b\n1;x;y;2\n3;u;v;4\n",
        SEMICOLON,
        &ReadingSettings::default(),
    );
    assert!(matches!(result, Err(SplitterError::UnnamedColumns(_))));
}

#[test]
fn several_columns_without_a_name_but_with_values_are_rejected() {
    let result = CsvSource::from_bytes(
        "x.csv",
        b"a;;;b;\n1;x;y;2;\n",
        SEMICOLON,
        &ReadingSettings::default(),
    );
    assert!(matches!(result, Err(SplitterError::UnnamedColumns(positions)) if positions == [2, 3]));
}

#[test]
fn empty_columns_without_a_name_can_be_kept() {
    let reading = ReadingSettings {
        leave_out_unnamed_empty_columns: false,
        ..ReadingSettings::default()
    };
    let one = CsvSource::from_bytes("x.csv", b"a;;b\n1;;2\n", SEMICOLON, &reading).unwrap();
    assert_eq!(one.headers(), ["a", "", "b"]);
    assert_eq!(one.left_out_columns(), 0);
    let several = CsvSource::from_bytes("x.csv", b"a;;;b\n1;;;2\n", SEMICOLON, &reading);
    assert!(
        matches!(several, Err(SplitterError::UnnamedColumns(positions)) if positions == [2, 3])
    );
}

#[test]
fn empty_rows_are_left_out_and_counted_unless_kept() {
    let bytes = b"a;b\n1;2\n;\n \t; \n3;4\n";
    let left_out = source(bytes, SEMICOLON);
    assert_eq!(left_out.records().count(), 2);
    assert_eq!(left_out.empty_rows_left_out(), 2);
    assert_eq!(left_out.profile().unwrap().rows, 2);

    let reading = ReadingSettings {
        leave_out_empty_rows: false,
        ..ReadingSettings::default()
    };
    let kept = CsvSource::from_bytes("x.csv", bytes, SEMICOLON, &reading).unwrap();
    assert_eq!(kept.records().count(), 4);
    assert_eq!(kept.empty_rows_left_out(), 0);
}

#[test]
fn quotes_can_be_read_as_plain_characters() {
    let bytes = b"Artikel;Bezeichnung\n1;Monitor 27\" matt\n2;\"Kabel\n";
    let reading = ReadingSettings {
        quotes_mark_fields: false,
        ..ReadingSettings::default()
    };
    let source = CsvSource::from_bytes("x.csv", bytes, SEMICOLON, &reading).unwrap();
    assert_eq!(
        source.column_values("Bezeichnung").unwrap(),
        ["Monitor 27\" matt", "\"Kabel"]
    );
}

#[test]
fn unknown_column_is_reported() {
    let source = source(b"a;b\n1;2\n", SEMICOLON);
    assert!(matches!(
        source.column_values("c"),
        Err(SplitterError::MissingColumn(_))
    ));
}

#[test]
fn ragged_rows_are_padded_with_empty_fields() {
    let source = source(b"a;b;c\n1;2;3\n4\n", SEMICOLON);
    let rows: Vec<Vec<String>> = source.records().map(Result::unwrap).collect();
    assert_eq!(rows[1], ["4", "", ""]);
}

#[test]
fn profile_counts_filled_rows_per_column() {
    let source = source(b"a;b\n1;\n2;x\n", SEMICOLON);
    let profile = source.profile().unwrap();
    assert_eq!(profile.rows, 2);
    assert_eq!(profile.columns[0].filled_rows, 2);
    assert_eq!(profile.columns[1].filled_rows, 1);
}

#[test]
fn a_column_profile_knows_the_delimiter_inside_values() {
    let source = source(b"a;b\n\"x;y\";1\nz;2\n", SEMICOLON);
    let profile = source.column_profile("a").unwrap();
    assert_eq!(profile.rows(), 2);
    let delimiter = CharacterIssue::Delimiter(';');
    assert_eq!(profile.characters().rows_with(delimiter), 1);
    assert_eq!(
        profile.rows_matching(&RowFilter::Characters(vec![delimiter])),
        [0]
    );
}

#[test]
fn sample_skips_empty_cells_and_spreads_evenly() {
    let values: Vec<String> = (0..10)
        .map(|n| n.to_string())
        .chain(["".to_string()])
        .collect();
    let sample = ColumnSample::evenly_spaced("n", values, 5);
    assert_eq!(sample.cells(), ["0", "2", "4", "6", "8"]);
}

#[test]
fn fingerprint_identifies_the_input_bytes() {
    let first = source(b"a;b\n1;2\n", SEMICOLON);
    let second = source(b"a;b\n1;3\n", SEMICOLON);
    assert_ne!(first.fingerprint(), second.fingerprint());
    assert_eq!(first.fingerprint().short().len(), 8);
}

#[test]
fn text_converted_twice_is_noticed_and_can_be_read_repaired() {
    let original = "Artikel;Bezeichnung\nA1;Größe M, Bügel grün\n";
    let (as_windows_1252, _, _) = encoding_rs::WINDOWS_1252.decode(original.as_bytes());
    let converted_twice = as_windows_1252.as_bytes();
    let garbled = source(converted_twice, SEMICOLON);
    let problem = garbled
        .encoding_problem()
        .expect("the garbled text is noticed");
    assert_eq!(problem.kind, ProblemKind::GarbledText);
    assert_eq!(problem.fixes, [Fix::ReadRepaired]);

    let repaired = CsvSource::from_bytes(
        "repaired.csv",
        converted_twice,
        SEMICOLON,
        &ReadingSettings::default().with_encoding(TextEncoding::Utf8Twice),
    )
    .unwrap();
    assert_eq!(
        repaired.column_values("Bezeichnung").unwrap(),
        ["Größe M, Bügel grün"]
    );
    assert!(repaired.encoding_problem().is_none());
}

#[test]
fn ordinary_german_text_is_not_taken_for_garbled() {
    let text = "Artikel;Bezeichnung\nA1;Größe M, Bügel grün, 5 €\n";
    assert!(
        source(text.as_bytes(), SEMICOLON)
            .encoding_problem()
            .is_none()
    );
    assert!(!TextEncoding::looks_converted_twice("plain ascii"));
}

#[test]
fn data_rows_know_their_line_whatever_ends_the_lines() {
    const EXPECTED_LINES: [u64; 2] = [2, 3];
    let line_feed = source(b"a;b\nx;y\nz;w\n", SEMICOLON);
    let carriage_return_line_feed = source(b"a;b\r\nx;y\r\nz;w\r\n", SEMICOLON);
    let with_byte_order_mark = source(b"\xef\xbb\xbfa;b\r\nx;y\r\nz;w\r\n", SEMICOLON);
    for read in [line_feed, carriage_return_line_feed, with_byte_order_mark] {
        let lines: Vec<u64> = read
            .records_as_read()
            .map(|record| record.unwrap().line)
            .collect();
        assert_eq!(lines, EXPECTED_LINES);
    }
}

fn comma_rows_with_extra_fields(rows: usize, with_extra_field: usize) -> String {
    let mut text = String::from("Name,Street,City\n");
    for row in 0..rows {
        let street = if row < with_extra_field {
            "24, place Kléber"
        } else {
            "Obere Str. 57"
        };
        text.push_str(&format!("Customer {row},{street},Berlin\n"));
    }
    text
}

#[test]
fn a_few_rows_with_extra_fields_do_not_hide_the_delimiter() {
    let source = source(comma_rows_with_extra_fields(20, 2).as_bytes(), SEMICOLON);
    assert_eq!(source.dialect().delimiter, COMMA);
    assert_eq!(source.delimiter_origin(), DelimiterOrigin::Detected);
}

#[test]
fn a_delimiter_many_rows_disagree_on_is_taken_but_only_assumed() {
    let source = source(comma_rows_with_extra_fields(20, 8).as_bytes(), SEMICOLON);
    assert_eq!(source.dialect().delimiter, COMMA);
    assert_eq!(source.delimiter_origin(), DelimiterOrigin::Assumed);
}

#[test]
fn without_any_candidate_the_preferred_delimiter_is_assumed() {
    let source = source(b"Name\nAnna\nBernd\n", SEMICOLON);
    assert_eq!(source.dialect().delimiter, SEMICOLON);
    assert_eq!(source.delimiter_origin(), DelimiterOrigin::Assumed);
}

#[test]
fn a_set_delimiter_is_chosen_not_detected() {
    let reading = ReadingSettings::default().with_delimiter(Delimiter::try_from(COMMA).unwrap());
    let source = CsvSource::from_bytes("x.csv", b"a,b\n1,2\n", SEMICOLON, &reading).unwrap();
    assert_eq!(source.delimiter_origin(), DelimiterOrigin::Chosen);
}

#[test]
fn a_one_column_reading_of_a_comma_file_names_the_comma_as_its_remedy() {
    let semicolon = Delimiter::try_from(SEMICOLON).unwrap();
    let comma = Delimiter::try_from(COMMA).unwrap();
    let reading = ReadingSettings::default().with_delimiter(semicolon);
    let text = comma_rows_with_extra_fields(20, 2);
    let source = CsvSource::from_bytes("x.csv", text.as_bytes(), SEMICOLON, &reading).unwrap();
    let findings = ReadingFinding::all_in(&source).unwrap();
    let finding = findings
        .iter()
        .find(|finding| finding.kind == FindingKind::OtherDelimiter(comma))
        .expect("the comma is named");
    assert!(finding.kind.needs_a_look());
    let remedy = finding.remedy.clone().expect("a remedy");
    let repaired = CsvSource::from_bytes(
        "x.csv",
        text.as_bytes(),
        SEMICOLON,
        &remedy.applied_to(reading),
    )
    .unwrap();
    assert_eq!(repaired.headers(), ["Name", "Street", "City"]);
    assert!(
        ReadingFinding::all_in(&repaired)
            .unwrap()
            .iter()
            .all(|finding| !matches!(finding.kind, FindingKind::OtherDelimiter(_)))
    );
}

#[test]
fn text_converted_twice_through_latin_1_is_repaired_not_stripped_of_controls() {
    let original = "Artikel;Bezeichnung\nA1;Größe M\n";
    let through_latin_1: String = original.bytes().map(char::from).collect();
    let garbled = source(through_latin_1.as_bytes(), SEMICOLON);
    let kinds: Vec<FindingKind> = ReadingFinding::all_in(&garbled)
        .unwrap()
        .into_iter()
        .map(|finding| finding.kind)
        .collect();
    assert_eq!(kinds, [FindingKind::ConvertedTwice]);

    let repaired = CsvSource::from_bytes(
        "repaired.csv",
        through_latin_1.as_bytes(),
        SEMICOLON,
        &ReadingSettings::default().with_encoding(TextEncoding::Utf8Twice),
    )
    .unwrap();
    assert_eq!(repaired.column_values("Bezeichnung").unwrap(), ["Größe M"]);
}

#[test]
fn files_that_are_not_text_are_named_as_such() {
    let reading = ReadingSettings::default();
    let workbook = CsvSource::from_bytes("book.csv", b"PK\x03\x04rest", SEMICOLON, &reading);
    assert!(matches!(
        workbook,
        Err(SplitterError::NotText(NotText::Workbook))
    ));
    let binary: Vec<u8> = (0..=255).cycle().take(2048).collect();
    let binary = CsvSource::from_bytes("noise.csv", binary, SEMICOLON, &reading);
    assert!(matches!(
        binary,
        Err(SplitterError::NotText(NotText::Binary))
    ));
    assert!(CsvSource::from_bytes("text.csv", b"a;b\n1;2\n", SEMICOLON, &reading).is_ok());
}

#[test]
fn rows_with_extra_fields_can_be_left_out_counted_and_listed() {
    let text = comma_rows_with_extra_fields(6, 2);
    let ragged = source(text.as_bytes(), SEMICOLON);
    let finding = ReadingFinding::all_in(&ragged)
        .unwrap()
        .into_iter()
        .find(|finding| finding.kind == FindingKind::ExtraFields)
        .expect("the extra fields are found");
    let remedy = finding.remedy.expect("leaving the rows out is offered");
    let reading = remedy.applied_to(ReadingSettings::default());
    assert!(reading.leave_out_rows_with_extra_fields);

    let left_out = CsvSource::from_bytes("x.csv", text.as_bytes(), SEMICOLON, &reading).unwrap();
    assert_eq!(left_out.records().count(), 4);
    let listed = left_out.rows_with_extra_fields_left_out();
    assert_eq!(listed.rows, 2);
    assert_eq!(listed.examples, ["line 2", "line 3"]);
    assert!(left_out.changes_content());
    assert!(
        ReadingFinding::all_in(&left_out)
            .unwrap()
            .iter()
            .all(|finding| finding.kind != FindingKind::ExtraFields)
    );
}

#[test]
fn utf8_cells_in_a_file_read_as_windows_1252_are_named() {
    let mut bytes = "Name;Ort\nMüller;Köln\n".as_bytes().to_vec();
    bytes.extend(windows_1252("Schäfer;Hamm\n"));
    let mixed = source(&bytes, SEMICOLON);
    assert_eq!(mixed.dialect().encoding, TextEncoding::Windows1252);
    let finding = ReadingFinding::all_in(&mixed)
        .unwrap()
        .into_iter()
        .find(|finding| finding.kind == FindingKind::MixedEncodings)
        .expect("the mix is named");
    assert_eq!(finding.rows.rows, 2);
    assert_eq!(finding.rows.examples[0], "line 2, Name");
    assert!(
        finding.remedy.is_none(),
        "no reading repairs both encodings"
    );
}

const GENERATED_TABLES: u64 = 300;

#[test]
fn generated_tables_read_back_as_they_were_generated() {
    for seed in 1..=GENERATED_TABLES {
        let table = GeneratedTable::new(seed);
        let case = format!(
            "seed {seed}: {:?} {:?} {:?}, title {:?}",
            table.delimiter as char, table.stored_as, table.line_end, table.title
        );
        let source = read_as_offered(&table.bytes(seed), SEMICOLON)
            .unwrap_or_else(|| panic!("{case}: the table reads"));
        assert_eq!(source.dialect().delimiter, table.delimiter, "{case}");
        assert_eq!(
            source.dialect().encoding,
            table.stored_as.encoding(),
            "{case}"
        );
        assert_eq!(source.headers(), table.header, "{case}");
        assert_eq!(source.rows_above_header(), table.title.rows(), "{case}");

        let kept: Vec<&GeneratedRow> = table.rows.iter().filter(|row| !row.is_empty()).collect();
        assert_eq!(
            source.empty_rows_left_out(),
            table.rows.len() - kept.len(),
            "{case}"
        );
        let records: Vec<SourceRecord> = source
            .source_records()
            .collect::<splitter_core::Result<_>>()
            .unwrap();
        assert_eq!(records.len(), kept.len(), "{case}");
        let width = table.header.len();
        for (record, row) in records.iter().zip(kept) {
            assert_eq!(
                record.fields,
                row.read_as(width),
                "{case}, line {}",
                row.line
            );
            assert_eq!(record.line, row.line, "{case}");
            let expected_width = match row.fields.len().cmp(&width) {
                std::cmp::Ordering::Equal => RecordWidth::AsHeader,
                std::cmp::Ordering::Greater => RecordWidth::ExtraFields,
                std::cmp::Ordering::Less => RecordWidth::MissingFields,
            };
            assert_eq!(record.width, expected_width, "{case}, line {}", row.line);
        }
    }
}

fn first_remedy(source: &CsvSource) -> Option<Remedy> {
    ReadingFinding::all_in(source)
        .unwrap()
        .into_iter()
        .find_map(|finding| finding.remedy)
}

#[test]
fn a_bare_title_above_a_comma_table_offers_the_comma_then_the_header_row() {
    let text =
        b"Artikelliste\n\nNr,Bezeichnung,Preis\nA-1,Gehause,\"12,50\"\nA-2,Rohr,3\nA-3,Muffe,4\n";
    let as_read = source(text, SEMICOLON);
    assert_eq!(as_read.headers(), ["Artikelliste"]);
    assert_eq!(
        first_remedy(&as_read),
        Some(Remedy::Delimiter(Delimiter::try_from(COMMA).unwrap()))
    );

    let with_comma = CsvSource::from_bytes(
        "test.csv",
        text.as_slice(),
        SEMICOLON,
        &ReadingSettings::default().with_delimiter(Delimiter::try_from(COMMA).unwrap()),
    )
    .unwrap();
    assert_eq!(
        first_remedy(&with_comma),
        Some(Remedy::HeaderRow(RowNumber::at_index(1)))
    );
}

#[test]
fn commas_in_values_below_a_bare_title_do_not_pass_for_the_delimiter() {
    let text = b"Artikelliste\nNr;Bezeichnung;Farbe\nA-1;x, y;rot, blau\nA-2;a, b;gruen, gelb\n";
    let as_read = source(text, SEMICOLON);
    assert_eq!(
        first_remedy(&as_read),
        Some(Remedy::HeaderRow(RowNumber::at_index(1)))
    );
}
