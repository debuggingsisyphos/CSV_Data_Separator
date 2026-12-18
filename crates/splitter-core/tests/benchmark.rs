//! Reading the files of the Pollock benchmark (MIT, see `data/pollock/NOTICE.md`): polluted
//! variants of one table, each with the dialect it was written in. A file counts as read right
//! as a user would read it: with the delimiter and header row splitter detects or offers. Files
//! without a header row or without data are left out, as splitter needs both.
//! `SPLITTER_POLLOCK=<polluted_files folder>` scores the whole benchmark instead of the subset.

mod support;

use serde::Deserialize;
use splitter_core::RowNumber;
use std::fmt;
use std::path::{Path, PathBuf};
use support::read_as_offered;

const PREFERRED_DELIMITER: u8 = b';';
/// The subset holds the hard cases (a polluted header row, a space as delimiter) more often than
/// the whole benchmark, where nearly 99 % of the files read right.
const MINIMUM_RIGHT_SHARE: f64 = 0.85;
const WHOLE_BENCHMARK: &str = "SPLITTER_POLLOCK";

/// What the benchmark says a file holds.
#[derive(Deserialize)]
struct Parameters {
    delimiter: String,
    header_lines: usize,
    preamble_lines: usize,
    n_columns: usize,
}

impl Parameters {
    fn of(file: &Path, benchmark: &Path) -> Self {
        let name = file.file_name().unwrap().to_string_lossy();
        let path = benchmark
            .join("parameters")
            .join(format!("{name}_parameters.json"));
        let text = std::fs::read_to_string(&path).expect("every file has its parameters");
        serde_json::from_str(&text).expect("parameters parse")
    }

    /// The clean table the file was polluted from: comma-separated, with its header first.
    fn cleaned(self) -> Self {
        Self {
            delimiter: ",".to_string(),
            header_lines: 1,
            preamble_lines: 0,
            ..self
        }
    }

    /// A delimiter of several characters is read by its first one.
    fn has_delimiter(&self, delimiter: u8) -> bool {
        self.delimiter.as_bytes().first() == Some(&delimiter)
    }

    fn has_header_and_data(&self) -> bool {
        self.header_lines > 0 && self.n_columns > 0
    }

    fn header_row(&self) -> RowNumber {
        RowNumber::at_index(self.preamble_lines)
    }
}

/// How splitter reads a file once the delimiter and header row it offers are taken.
struct Reading {
    delimiter: u8,
    header_row: RowNumber,
    columns: usize,
}

impl Reading {
    fn of(file: &Path) -> Option<Self> {
        let bytes = std::fs::read(file).ok()?;
        let source = read_as_offered(&bytes, PREFERRED_DELIMITER)?;
        Some(Self {
            delimiter: source.dialect().delimiter,
            header_row: source.reading().header_row,
            columns: source.headers().len(),
        })
    }
}

#[derive(Default)]
struct Score {
    files: usize,
    delimiter: usize,
    header_row: usize,
    columns: usize,
    wrong: Vec<String>,
}

impl Score {
    fn of(files: &[(PathBuf, Parameters)]) -> Self {
        let mut score = Self::default();
        for (file, truth) in files {
            score.count(file, truth, Reading::of(file));
        }
        score
    }

    fn count(&mut self, file: &Path, truth: &Parameters, reading: Option<Reading>) {
        self.files += 1;
        let Some(reading) = reading else {
            self.wrong.push(format!("{}: not read", file.display()));
            return;
        };
        let delimiter_right = truth.has_delimiter(reading.delimiter);
        let header_right = reading.header_row == truth.header_row();
        let columns_right = reading.columns == truth.n_columns;
        self.delimiter += usize::from(delimiter_right);
        self.header_row += usize::from(header_right);
        self.columns += usize::from(columns_right);
        if !(delimiter_right && header_right && columns_right) {
            self.wrong.push(format!(
                "{}: delimiter {:?}, header row {}, {} columns",
                file.display(),
                reading.delimiter as char,
                reading.header_row,
                reading.columns
            ));
        }
    }

    fn shares(&self) -> [(&'static str, f64); 3] {
        let share = |right: usize, of: usize| right as f64 / of.max(1) as f64;
        [
            ("delimiter", share(self.delimiter, self.files)),
            ("header row", share(self.header_row, self.files)),
            ("columns", share(self.columns, self.files)),
        ]
    }

    fn is_perfect(&self) -> bool {
        self.wrong.is_empty()
    }
}

impl fmt::Display for Score {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} files:", self.files)?;
        for (what, share) in self.shares() {
            write!(f, " {what} {:.1} %", share * 100.0)?;
        }
        for wrong in &self.wrong {
            write!(f, "\n  {wrong}")?;
        }
        Ok(())
    }
}

fn benchmark_folder() -> PathBuf {
    std::env::var_os(WHOLE_BENCHMARK)
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/pollock"))
}

/// The files of one folder of the benchmark that have a header row and data, with what the
/// benchmark says about each.
fn files_in(folder: &str) -> Vec<(PathBuf, Parameters)> {
    let benchmark = benchmark_folder();
    let mut files: Vec<PathBuf> = std::fs::read_dir(benchmark.join(folder))
        .expect("the benchmark folder exists")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "csv"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|file| {
            let parameters = Parameters::of(&file, &benchmark);
            (file, parameters)
        })
        .filter(|(_, parameters)| parameters.has_header_and_data())
        .collect()
}

#[test]
fn clean_files_are_read_exactly() {
    let files: Vec<(PathBuf, Parameters)> = files_in("clean")
        .into_iter()
        .map(|(file, parameters)| (file, parameters.cleaned()))
        .collect();
    let score = Score::of(&files);
    assert!(score.is_perfect(), "{score}");
}

#[test]
fn polluted_files_are_read_right_often_enough() {
    let score = Score::of(&files_in("csv"));
    println!("{score}");
    for (what, share) in score.shares() {
        assert!(share >= MINIMUM_RIGHT_SHARE, "{what}: {score}");
    }
}
