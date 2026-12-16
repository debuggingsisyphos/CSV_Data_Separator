pub const ROWS: usize = 1_000;

/// A small reproducible random source, so generated columns are the same in every run.
pub struct Seeded(pub u64);

impl Seeded {
    pub fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }

    pub fn pick<'a>(&mut self, choices: &[&'a str]) -> &'a str {
        choices[self.below(choices.len())]
    }
}

/// Generated columns with known oddities at known rows.
pub struct Generated;

impl Generated {
    pub const ZERO_ROWS: [usize; 3] = [10, 400, 777];
    pub const PLACEHOLDER_ROWS: [usize; 2] = [500, 503];
    pub const DOUBLE_SPACE_ROWS: [usize; 2] = [3, 30];
    pub const VARIANT_ROW: usize = 42;
    pub const BRACKET_ROWS: [usize; 4] = [5, 6, 7, 8];

    pub fn prices(seed: u64) -> Vec<String> {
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

    pub fn mixed_text(seed: u64) -> Vec<String> {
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

    pub fn ids(seed: u64) -> Vec<String> {
        let mut random = Seeded(seed);
        (0..ROWS)
            .map(|_| format!("{}", 1_000_000 + random.below(9_000_000)))
            .collect()
    }

    pub fn dates(seed: u64) -> Vec<String> {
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
