mod support;

use splitter_core::normalize::NormalizationChain;
use splitter_core::{
    MapLookup, NormalizeOp, RuleDefinition, TextSignature, Tokenizer, UnmappedPolicy,
};
use std::collections::BTreeMap;
use std::path::Path;

fn texts(cell: &str) -> Vec<String> {
    Tokenizer::default()
        .tokenize(cell)
        .into_iter()
        .map(|token| token.text)
        .collect()
}

#[test]
fn tokenizer_keeps_decimal_commas_hyphens_and_inch_marks() {
    assert_eq!(
        texts("Intel Core i7-12700K, 12C/20T, 3,60GHz, 15,6\" boxed"),
        [
            "Intel",
            "Core",
            "i7-12700K",
            "12C",
            "20T",
            "3,60GHz",
            "15,6\"",
            "boxed"
        ]
    );
}

#[test]
fn tokenizer_reports_byte_spans_into_the_original_cell() {
    let cell = "Kühler, 3,6 GHz";
    for token in Tokenizer::default().tokenize(cell) {
        assert_eq!(&cell[token.span.clone()], token.text);
    }
}

#[test]
fn signature_generalizes_numbers_and_ignores_spacing() {
    assert_eq!(TextSignature::of("3,6 GHz"), TextSignature::of("12GHz"));
    assert!(TextSignature::of("16GB").occurs_in(&TextSignature::of("x 8 GB DDR5")));
}

fn matches(rule: &RuleDefinition, cell: &str) -> Vec<String> {
    rule.compile()
        .unwrap()
        .find(cell)
        .into_iter()
        .map(|found| found.value)
        .collect()
}

#[test]
fn token_pattern_respects_half_word_boundaries() {
    let rule = RuleDefinition::pattern(RuleDefinition::token_pattern(r#"(\d+(?:[.,]\d+)?)""#));
    assert_eq!(matches(&rule, "Display 15,6\", 14\""), ["15,6", "14"]);
    assert!(matches(&rule, "x15\"").is_empty());
}

#[test]
fn unless_discards_overlapping_matches_only() {
    let rule = RuleDefinition::pattern(RuleDefinition::literal_token_pattern("Kühler"))
        .with_unless(Some(r"(?i)\bohne\s+Kühler".to_string()));
    assert!(matches(&rule, "boxed, ohne Kühler").is_empty());
    assert_eq!(matches(&rule, "boxed, mit Kühler").len(), 1);
    assert_eq!(matches(&rule, "ohne Lüfter, mit Kühler").len(), 1);
}

#[test]
fn vocabulary_matches_longest_entry_first_and_returns_canonical_spelling() {
    let rule = RuleDefinition::vocabulary(vec![
        "Core".into(),
        "Core Ultra".into(),
        "AMD".into(),
        "amd".into(),
    ]);
    assert_eq!(
        matches(&rule, "intel core ultra 7, amd"),
        ["Core Ultra", "AMD"]
    );
}

#[test]
fn vocabulary_entries_are_escaped() {
    let rule = RuleDefinition::vocabulary(vec!["C++".into()]);
    assert_eq!(matches(&rule, "Sprache C++"), ["C++"]);
}

#[test]
fn rule_needs_exactly_one_of_pattern_and_values() {
    let both = RuleDefinition {
        pattern: Some("a".into()),
        values: Some(vec!["a".into()]),
        ..RuleDefinition::default()
    };
    assert!(both.compile().is_err());
    assert!(RuleDefinition::default().compile().is_err());
}

#[test]
fn missing_capture_group_is_rejected() {
    let rule = RuleDefinition {
        group: Some(2),
        ..RuleDefinition::pattern("(a)")
    };
    assert!(rule.compile().is_err());
}

fn normalize(ops: Vec<NormalizeOp>, value: &str) -> (String, bool) {
    let chain = NormalizationChain::compile(&ops, Path::new(".")).unwrap();
    let normalized = chain.normalize(value);
    (normalized.text, normalized.unmapped)
}

fn map(table: &[(&str, &str)], default: UnmappedPolicy) -> NormalizeOp {
    NormalizeOp::Map(MapLookup {
        table: Some(
            table
                .iter()
                .map(|(from, to)| (from.to_string(), to.to_string()))
                .collect::<BTreeMap<_, _>>(),
        ),
        file: None,
        case_insensitive: true,
        default,
    })
}

#[test]
fn normalization_ops_apply_in_order() {
    let ops = vec![
        NormalizeOp::Trim,
        NormalizeOp::Replace {
            from: ",".into(),
            to: ".".into(),
            whole_cell: false,
        },
        NormalizeOp::RegexReplace {
            pattern: r"(\d+)\.0+$".into(),
            with: "$1".into(),
            whole_cell: false,
        },
    ];
    assert_eq!(normalize(ops, " 3,00 ").0, "3");
    assert_eq!(normalize(vec![NormalizeOp::Uppercase], "ghz").0, "GHZ");
    assert_eq!(normalize(vec![NormalizeOp::Lowercase], "GHz").0, "ghz");
}

#[test]
fn map_handles_case_and_every_unmapped_policy() {
    let table = [("Win11 Pro", "Windows 11 Pro")];
    assert_eq!(
        normalize(vec![map(&table, UnmappedPolicy::Keep)], "win11 pro").0,
        "Windows 11 Pro"
    );
    assert_eq!(
        normalize(vec![map(&table, UnmappedPolicy::Keep)], "Linux"),
        ("Linux".into(), false)
    );
    assert_eq!(
        normalize(vec![map(&table, UnmappedPolicy::Empty)], "Linux"),
        (String::new(), false)
    );
    assert_eq!(
        normalize(vec![map(&table, UnmappedPolicy::Error)], "Linux"),
        ("Linux".into(), true)
    );
}

#[test]
fn map_reads_a_two_column_file_relative_to_the_base_directory() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir(directory.path().join("maps")).unwrap();
    std::fs::write(
        directory.path().join("maps/os.csv"),
        "from;to\nWin11 Pro;Windows 11 Pro\n",
    )
    .unwrap();
    let op = NormalizeOp::Map(MapLookup {
        table: None,
        file: Some("maps/os.csv".into()),
        case_insensitive: true,
        default: UnmappedPolicy::Keep,
    });
    let chain = NormalizationChain::compile(&[op], directory.path()).unwrap();
    assert_eq!(chain.normalize("WIN11 PRO").text, "Windows 11 Pro");
    assert_eq!(chain.map_files().len(), 1);
}
