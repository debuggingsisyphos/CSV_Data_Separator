#![allow(dead_code)]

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
