#![allow(dead_code)]

use splitter_core::{CsvSource, ReadingFinding, ReadingSettings, Remedy, SplitterError};
use std::path::PathBuf;

pub const SEMICOLON: u8 = b';';
pub const COMMA: u8 = b',';

pub fn demo_path(file_name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/demo")
        .join(file_name)
}

pub fn demo_text(file_name: &str) -> String {
    std::fs::read_to_string(demo_path(file_name)).expect("demo file exists")
}

pub fn windows_1252(text: &str) -> Vec<u8> {
    let (bytes, _, had_unmappable) = encoding_rs::WINDOWS_1252.encode(text);
    assert!(
        !had_unmappable,
        "fixture text must be representable in Windows-1252"
    );
    bytes.into_owned()
}
pub mod generated;

const READINGS_OFFERED_AT_MOST: usize = 4;

/// Reads the bytes as a user would: taking the delimiter or header row splitter offers first, one
/// at a time, as long as it offers another, with `preferred` as the delimiter of the user's
/// language.
pub fn read_as_offered(bytes: &[u8], preferred: u8) -> Option<CsvSource> {
    let mut reading = ReadingSettings::default();
    for _ in 0..READINGS_OFFERED_AT_MOST {
        let source = match CsvSource::from_bytes("offered.csv", bytes, preferred, &reading) {
            Ok(source) => source,
            Err(SplitterError::HeaderFurtherDown(header_row)) => {
                reading = reading.with_header_row(header_row);
                continue;
            }
            Err(_) => return None,
        };
        let first_offered = ReadingFinding::all_in(&source)
            .ok()?
            .into_iter()
            .filter_map(|finding| finding.remedy)
            .find(|remedy| matches!(remedy, Remedy::Delimiter(_) | Remedy::HeaderRow(_)));
        match first_offered {
            Some(remedy) => reading = remedy.applied_to(reading),
            None => return Some(source),
        }
    }
    None
}
