use splitter_core::TextEncoding;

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

/// How a generated table is stored as bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoredAs {
    Utf8,
    Utf8WithByteOrderMark,
    Windows1252,
    Utf16LeWithByteOrderMark,
}

impl StoredAs {
    const ALL: [Self; 4] = [
        Self::Utf8,
        Self::Utf8WithByteOrderMark,
        Self::Windows1252,
        Self::Utf16LeWithByteOrderMark,
    ];
    const UTF8_BYTE_ORDER_MARK: &'static str = "\u{feff}";

    pub fn encoding(self) -> TextEncoding {
        match self {
            Self::Utf8 | Self::Utf8WithByteOrderMark => TextEncoding::Utf8,
            Self::Windows1252 => TextEncoding::Windows1252,
            Self::Utf16LeWithByteOrderMark => TextEncoding::Utf16Le,
        }
    }

    pub fn bytes(self, text: &str) -> Vec<u8> {
        match self {
            Self::Utf8 => text.as_bytes().to_vec(),
            Self::Utf8WithByteOrderMark => {
                format!("{}{text}", Self::UTF8_BYTE_ORDER_MARK).into_bytes()
            }
            Self::Windows1252 => super::windows_1252(text),
            Self::Utf16LeWithByteOrderMark => format!("{}{text}", Self::UTF8_BYTE_ORDER_MARK)
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect(),
        }
    }
}

/// The title a generated table may have above its header, followed by an empty row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Title {
    None,
    /// The title in the first field, the others empty, as spreadsheets save it.
    Padded,
    /// The title alone on its line, without delimiters.
    Bare,
}

impl Title {
    const ALL: [Self; 3] = [Self::None, Self::Padded, Self::Bare];
    const TEXT: &'static str = "Artikelliste";

    /// The rows above the header as read: a line without fields is no row.
    pub fn rows(self) -> usize {
        match self {
            Self::None => 0,
            Self::Padded => 2,
            Self::Bare => 1,
        }
    }

    fn lines(self, columns: usize) -> Vec<Vec<String>> {
        let padded = |first: &str| {
            std::iter::once(first.to_string())
                .chain(std::iter::repeat_n(String::new(), columns - 1))
                .collect()
        };
        match self {
            Self::None => Vec::new(),
            Self::Padded => vec![padded(Self::TEXT), padded("")],
            Self::Bare => vec![vec![Self::TEXT.to_string()], Vec::new()],
        }
    }
}

/// A data row as generated, with what reading it must give.
#[derive(Debug, Clone)]
pub struct GeneratedRow {
    pub fields: Vec<String>,
    /// The line of the file the row starts on, counted from 1.
    pub line: u64,
}

impl GeneratedRow {
    pub fn is_empty(&self) -> bool {
        self.fields.iter().all(String::is_empty)
    }

    /// The fields as read below a header of this width: cut, or filled up with empty ones.
    pub fn read_as(&self, header_width: usize) -> Vec<String> {
        let mut fields = self.fields.clone();
        fields.resize(header_width, String::new());
        fields
    }
}

/// A table with the oddities of real exports, all known: delimiter, quoting, line ends, byte
/// order marks, encodings, a title above the header, rows with extra or missing fields, empty
/// rows, and values spanning lines.
#[derive(Debug, Clone)]
pub struct GeneratedTable {
    pub delimiter: u8,
    pub stored_as: StoredAs,
    pub line_end: &'static str,
    pub title: Title,
    pub header: Vec<String>,
    pub rows: Vec<GeneratedRow>,
}

impl GeneratedTable {
    const DELIMITERS: [u8; 4] = *b";,\t|";
    const LINE_ENDS: [&'static str; 2] = ["\n", "\r\n"];
    const COLUMNS: [&'static str; 8] = [
        "Nr",
        "Bezeichnung",
        "Größe",
        "Preis",
        "Farbe",
        "Lager",
        "Hinweis",
        "Datum",
    ];
    const VALUES: [&'static str; 14] = [
        "Gehäuse",
        "Müller & Söhne",
        "Straße 5",
        "rot",
        "12,50 €",
        "24\" Monitor",
        "Zeile eins\nZeile zwei",
        "a;b",
        "x, y",
        "Spalte\tmit Tab",
        "Rohr | Muffe",
        "",
        "Ø 20 mm",
        "07.03.2024",
    ];
    const FEWEST_COLUMNS: usize = 3;
    const FEWEST_ROWS: usize = 20;
    const MORE_ROWS_AT_MOST: usize = 40;
    /// One row in this many has an extra field, misses one, or is empty.
    const ODD_ROW_EVERY: usize = 9;
    /// One field in this many is quoted though it need not be.
    const NEEDLESS_QUOTES_EVERY: usize = 5;

    pub fn new(seed: u64) -> Self {
        let mut random = Seeded(seed);
        let delimiter = Self::DELIMITERS[random.below(Self::DELIMITERS.len())];
        let stored_as = StoredAs::ALL[random.below(StoredAs::ALL.len())];
        let line_end = Self::LINE_ENDS[random.below(Self::LINE_ENDS.len())];
        let title = Title::ALL[random.below(Title::ALL.len())];
        let columns =
            Self::FEWEST_COLUMNS + random.below(Self::COLUMNS.len() - Self::FEWEST_COLUMNS + 1);
        let header: Vec<String> = Self::COLUMNS[..columns]
            .iter()
            .map(|name| name.to_string())
            .collect();
        let row_count = Self::FEWEST_ROWS + random.below(Self::MORE_ROWS_AT_MOST);
        let mut line = (title.lines(columns).len() + 2) as u64;
        let mut rows = Vec::with_capacity(row_count);
        for number in 0..row_count {
            let mut fields: Vec<String> = std::iter::once(format!("A-{}", 1_000 + number))
                .chain((1..columns).map(|_| random.pick(&Self::VALUES).to_string()))
                .collect();
            if random.below(Self::ODD_ROW_EVERY) == 0 {
                match random.below(3) {
                    0 => fields.push(random.pick(&Self::VALUES).to_string()),
                    1 => {
                        fields.pop();
                    }
                    _ => fields.iter_mut().for_each(String::clear),
                }
            }
            let row = GeneratedRow { fields, line };
            line += 1 + row
                .fields
                .iter()
                .map(|field| field.matches('\n').count() as u64)
                .sum::<u64>();
            rows.push(row);
        }
        Self {
            delimiter,
            stored_as,
            line_end,
            title,
            header,
            rows,
        }
    }

    pub fn bytes(&self, seed: u64) -> Vec<u8> {
        let mut random = Seeded(seed);
        let mut lines: Vec<String> = self
            .title
            .lines(self.header.len())
            .iter()
            .map(|fields| self.line(fields, &mut random))
            .collect();
        lines.push(self.line(&self.header, &mut random));
        for row in &self.rows {
            lines.push(self.line(&row.fields, &mut random));
        }
        let mut text = lines.join(self.line_end);
        text.push_str(self.line_end);
        self.stored_as.bytes(&text)
    }

    fn line(&self, fields: &[String], random: &mut Seeded) -> String {
        let delimiter = (self.delimiter as char).to_string();
        fields
            .iter()
            .map(|field| self.quoted(field, random.below(Self::NEEDLESS_QUOTES_EVERY) == 0))
            .collect::<Vec<_>>()
            .join(&delimiter)
    }

    fn quoted(&self, field: &str, anyway: bool) -> String {
        let needs_quotes = field.chars().any(|character| {
            matches!(character, '"' | '\n' | '\r') || character == self.delimiter as char
        });
        if needs_quotes || (anyway && !field.is_empty()) {
            format!("\"{}\"", field.replace('"', "\"\""))
        } else {
            field.to_string()
        }
    }
}
