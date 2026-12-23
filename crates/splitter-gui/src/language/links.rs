use super::{Counted, Template};

/// Rules that read a column another rule extracts, in one language.
pub struct LinkTexts {
    pub reads_from: &'static str,
    pub reads_from_hint: &'static str,
    pub whole_cell: Template,
    pub filled_rows: Template,
    pub filled_rows_hint: &'static str,
    pub extracted_from: Template,
    pub reads_rows: Template,
    pub search_within: &'static str,
    pub search_within_hint: &'static str,
    pub stop_searching: &'static str,
    pub stop_searching_hint: &'static str,
    pub searching_in: Template,
    pub no_longer_searching_in: Template,
    pub suggestions_in: Template,
    pub left_in: Template,
    pub left_in_hint: &'static str,
    pub rules: Counted,
    pub remove_with_readers: Template,
    pub remove_with_readers_hint: Template,
    pub read_by_others: Template,
    pub also_changes: Template,
    pub also_changes_hint: &'static str,
}
