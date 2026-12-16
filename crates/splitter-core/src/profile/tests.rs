use super::*;

const ROWS: usize = 1_000;
const DELIMITER: char = ';';

/// A small reproducible random source, so generated columns are the same in every run.
struct Seeded(u64);

impl Seeded {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    fn pick<'a>(&mut self, choices: &[&'a str]) -> &'a str {
        choices[self.below(choices.len())]
    }
}

/// Generated columns with known oddities at known rows.
struct Generated;

impl Generated {
    const ZERO_ROWS: [usize; 3] = [10, 400, 777];
    const PLACEHOLDER_ROWS: [usize; 2] = [500, 503];
    const DOUBLE_SPACE_ROWS: [usize; 2] = [3, 30];
    const VARIANT_ROW: usize = 42;
    const BRACKET_ROWS: [usize; 4] = [5, 6, 7, 8];

    fn prices(seed: u64) -> Vec<String> {
        let mut random = Seeded(seed);
        (0..ROWS)
            .map(|row| {
                if Self::ZERO_ROWS.contains(&row) {
                    "0,00 €".to_string()
                } else if Self::PLACEHOLDER_ROWS.contains(&row) {
                    "k.A.".to_string()
                } else {
                    let euros = 1 + random.below(2_000);
                    let cents = random.below(100);
                    format!("{euros},{cents:02} €")
                }
            })
            .collect()
    }

    fn mixed_text(seed: u64) -> Vec<String> {
        let mut random = Seeded(seed);
        let words = ["Gehäuse", "Rahmen", "Platte", "Deckel"];
        let colours = ["rot", "blau", "grün"];
        (0..ROWS)
            .map(|row| {
                let word = if row == Self::VARIANT_ROW {
                    "Gehause"
                } else {
                    random.pick(&words)
                };
                let gap = if Self::DOUBLE_SPACE_ROWS.contains(&row) {
                    "  "
                } else {
                    " "
                };
                let size = 10 + random.below(90);
                let tail = if Self::BRACKET_ROWS.contains(&row) {
                    " (Muster)"
                } else {
                    ""
                };
                format!("{word}{gap}{}, {size}mm{tail}", random.pick(&colours))
            })
            .collect()
    }

    fn ids(seed: u64) -> Vec<String> {
        let mut random = Seeded(seed);
        (0..ROWS)
            .map(|_| format!("{}", 1_000_000 + random.below(9_000_000)))
            .collect()
    }

    fn dates(seed: u64) -> Vec<String> {
        let mut random = Seeded(seed);
        (0..ROWS)
            .map(|_| {
                let day = 1 + random.below(28);
                let month = 1 + random.below(12);
                format!("{day:02}.{month:02}.2024")
            })
            .collect()
    }
}

fn profile(values: Vec<String>) -> ColumnProfile {
    ColumnProfile::of("Spalte", values, DELIMITER)
}

#[test]
fn prices_read_as_amounts_with_zeros_and_placeholders() {
    let profile = profile(Generated::prices(7));
    let amounts = profile.amounts().expect("a price column reads as amounts");
    assert_eq!(amounts.mark(), DecimalMark::Comma);
    assert_eq!(amounts.zero_rows(), Generated::ZERO_ROWS.len());
    assert_eq!(amounts.unreadable_rows(), Generated::PLACEHOLDER_ROWS.len());
    assert_eq!(amounts.readable_rows() + amounts.unreadable_rows(), ROWS);
    let binned: usize = amounts.bins().iter().map(|bin| bin.rows).sum();
    assert_eq!(binned, amounts.readable_rows());

    let zeros = RowFilter::Amount {
        mark: amounts.mark(),
        filter: AmountFilter::zero(),
    };
    assert_eq!(profile.rows_matching(&zeros), Generated::ZERO_ROWS);
    let unreadable = RowFilter::Amount {
        mark: amounts.mark(),
        filter: AmountFilter::Unreadable,
    };
    assert_eq!(
        profile.rows_matching(&unreadable),
        Generated::PLACEHOLDER_ROWS
    );
    assert_eq!(profile.views()[0], ProfileView::Shapes);
}

#[test]
fn rare_placeholders_are_rare_shapes_that_sit_together() {
    let profile = profile(Generated::prices(7));
    let rare: Vec<&ShapeCount> = profile.shapes().rare().collect();
    assert_eq!(rare.len(), 1);
    assert_eq!(rare[0].rows, Generated::PLACEHOLDER_ROWS);
    let filter = RowFilter::Shape(rare[0].shape.clone());
    assert_eq!(profile.rows_matching(&filter), Generated::PLACEHOLDER_ROWS);

    assert_eq!(
        profile.positions().marked_rows(),
        Generated::PLACEHOLDER_ROWS.len()
    );
    assert_eq!(profile.frequent().placeholders()[0].value, "k.A.");
    assert!(profile.has_findings(ProfileView::FrequentValues));
}

#[test]
fn mixed_text_shows_parts_spaces_spellings_and_brackets() {
    let profile = profile(Generated::mixed_text(11));
    assert!(profile.amounts().is_none());
    assert!(!profile.views().contains(&ProfileView::Distribution));

    let double_spaces = RowFilter::Character(CharacterIssue::DoubleSpace);
    assert_eq!(
        profile.rows_matching(&double_spaces),
        Generated::DOUBLE_SPACE_ROWS
    );
    let first = Generated::DOUBLE_SPACE_ROWS[0];
    let value = &profile.values()[first];
    let marks = double_spaces.marks(value);
    assert_eq!(marks.len(), 1);
    assert_eq!(&value[marks[0].clone()], "  ");

    let brackets = RowFilter::Part(PartKind::Bracketed);
    assert_eq!(profile.rows_matching(&brackets), Generated::BRACKET_ROWS);
    let bracketed = profile
        .parts()
        .counts()
        .iter()
        .find(|count| count.kind == PartKind::Bracketed)
        .expect("bracketed parts");
    assert!(profile.parts().is_rare(bracketed));
    let suffixed = profile
        .parts()
        .counts()
        .iter()
        .find(|count| count.kind == PartKind::NumberWithSuffix)
        .expect("numbers with a suffix");
    assert_eq!(suffixed.rows, ROWS);

    let group = &profile.spellings().groups()[0];
    assert_eq!(group.usual, "Gehäuse");
    assert_eq!(group.variants[0].spelling, "Gehause");
    let variant = RowFilter::Spelling("Gehause".to_string());
    assert_eq!(profile.rows_matching(&variant), [Generated::VARIANT_ROW]);
    let value = &profile.values()[Generated::VARIANT_ROW];
    let marked: Vec<&str> = variant
        .marks(value)
        .into_iter()
        .map(|span| &value[span])
        .collect();
    assert_eq!(marked, ["Gehause"]);
}

#[test]
fn ids_are_one_kind_of_number_without_findings_in_shapes() {
    let profile = profile(Generated::ids(3));
    assert_eq!(profile.shapes().counts().len(), 1);
    assert!(!profile.has_findings(ProfileView::Shapes));
    assert_eq!(profile.parts().counts().len(), 1);
    assert_eq!(
        profile.parts().counts()[0].kind,
        PartKind::Number { digits: 7 }
    );
    assert!(!profile.has_findings(ProfileView::Characters));
    assert!(!profile.has_findings(ProfileView::Spellings));
}

#[test]
fn dates_are_no_amounts_and_one_length() {
    let profile = profile(Generated::dates(5));
    assert!(profile.amounts().is_none());
    assert_eq!(profile.lengths().bins().len(), 1);
    assert_eq!(profile.lengths().bins()[0].rows, ROWS);
    let ten_characters = RowFilter::Length(10..=10);
    assert_eq!(profile.rows_matching(&ten_characters).len(), ROWS);
}

#[test]
fn an_empty_column_has_nothing_to_report() {
    let profile = profile(vec![String::new(); ROWS]);
    assert_eq!(profile.filled_rows(), 0);
    assert!(profile.amounts().is_none());
    assert!(profile.shapes().counts().is_empty());
    assert!(profile.lengths().bins().is_empty());
    assert!(
        profile
            .views()
            .iter()
            .all(|&view| !profile.has_findings(view))
    );
    assert_eq!(
        profile
            .rows_matching(&RowFilter::Value(String::new()))
            .len(),
        ROWS
    );
}

#[test]
fn a_repeated_value_is_one_frequent_value() {
    let profile = profile(vec!["gleich".to_string(); ROWS]);
    assert_eq!(profile.frequent().distinct(), 1);
    assert_eq!(profile.frequent().top()[0].rows, ROWS);
    assert!(
        profile
            .views()
            .iter()
            .all(|&view| !profile.has_findings(view))
    );
    let block = RowFilter::Rows(100..200);
    assert_eq!(
        profile.rows_matching(&block),
        (100..200).collect::<Vec<_>>()
    );
}
