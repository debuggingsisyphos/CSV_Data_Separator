use super::{Counted, Template, texts};
use splitter_core::{
    ColumnScope, FindingKind, HiddenCharacter, NormalizeOp, ReadingFinding, Remedy,
};

/// What the reading page (layer 1) says: the settings, the preparation rules, the preview, what
/// looks off, the rule editor and the character list.
pub struct ReadingTexts {
    pub settings_title: &'static str,
    pub encoding: &'static str,
    pub delimiter: &'static str,
    pub detected: Template,
    pub assumed: Template,
    pub semicolon: &'static str,
    pub comma: &'static str,
    pub tab: &'static str,
    pub vertical_bar: &'static str,
    pub quotes_mark_fields: &'static str,
    pub quotes_mark_fields_hint: &'static str,
    pub header_row: &'static str,
    pub header_row_hint: &'static str,
    pub leave_out_empty_rows: &'static str,
    pub leave_out_unnamed_columns: &'static str,
    pub leave_out_hint: &'static str,
    pub leave_out_extra_fields: &'static str,
    pub leave_out_extra_fields_hint: &'static str,

    pub preparation_title: &'static str,
    pub preparation_hint: &'static str,
    pub no_rules: &'static str,
    pub add_rule: &'static str,
    pub add_rule_hint: &'static str,
    pub ready_made: &'static str,
    pub ready_made_hint: &'static str,
    pub characters_button: &'static str,
    pub characters_hint: &'static str,
    pub rule_switch_hint: &'static str,
    pub edit_rule: &'static str,
    pub move_rule_up: &'static str,
    pub move_rule_down: &'static str,
    pub remove_rule: &'static str,
    pub cells_changed: Counted,

    pub all_columns: &'static str,
    pub all_columns_but: Template,
    pub replace_with: Template,
    pub remove_text: Template,
    pub replace_pattern: Template,
    pub whole_cells_only: &'static str,
    pub map_values: &'static str,
    pub trim: &'static str,
    pub lowercase: &'static str,
    pub uppercase: &'static str,
    pub non_breaking_spaces: &'static str,
    pub invisible_characters: &'static str,
    pub control_characters: &'static str,
    pub collapse_spaces: &'static str,

    pub file_as_read: Template,
    pub reading_file: &'static str,
    pub as_read: &'static str,
    pub original: &'static str,
    pub original_hint: &'static str,
    pub change_of: Template,
    pub no_changes: &'static str,
    pub previous_change: &'static str,
    pub next_change: &'static str,
    pub only_changed_rows: &'static str,
    pub showing_rows_of: Template,
    pub show_all_rows: &'static str,
    pub left_out: &'static str,
    pub header_mark: &'static str,
    pub make_header_hint: &'static str,
    pub row_and_column: Template,
    pub choose_a_cell: &'static str,

    pub findings_title: &'static str,
    pub nothing_looks_off: &'static str,
    pub show: &'static str,
    pub show_hint: &'static str,
    pub read_as: Template,
    pub read_with_delimiter: Template,
    pub read_names_from: Template,
    pub read_quotes_as_text: &'static str,
    pub add_ready_made_rule: &'static str,
    pub converted_twice: Counted,
    pub mixed_encodings: Counted,
    pub unreadable_characters: Counted,
    pub non_breaking_spaces_found: Counted,
    pub invisible_characters_found: Counted,
    pub control_characters_found: Counted,
    pub extra_spaces: Counted,
    pub empty_rows_kept: Counted,
    pub extra_fields: Counted,
    pub quote_not_closed: Counted,
    pub repeated_header: Counted,
    pub rule_for_missing_column: Template,
    pub other_delimiter: Template,
    pub extra_fields_advice: &'static str,
    pub quote_not_closed_advice: &'static str,
    pub repeated_header_advice: &'static str,
    pub mixed_encodings_advice: &'static str,
    pub missing_column_advice: &'static str,
    pub other_columns: &'static str,
    pub does_not_fit: &'static str,

    pub read_like_this: &'static str,
    pub read_like_this_hint: &'static str,
    pub back_to_columns: &'static str,
    pub header_row_number: Template,
    pub fix_header_first: &'static str,
    pub change_dialog_title: &'static str,
    pub change_dialog_changed: &'static str,
    pub change_dialog_gone: &'static str,
    pub cancel: &'static str,
    pub confirm: &'static str,

    pub rule_title: &'static str,
    pub replace: &'static str,
    pub with: &'static str,
    pub regex: &'static str,
    pub regex_hint: &'static str,
    pub whole_cells: &'static str,
    pub whole_cells_hint: &'static str,
    pub columns: &'static str,
    pub all_columns_choice: &'static str,
    pub only_these_columns: &'static str,
    pub changes: &'static str,
    pub except_column_hint: &'static str,
    pub include_column_hint: &'static str,
    pub only_one_column: Template,
    pub only_this_column: &'static str,
    pub nothing_to_replace: &'static str,
    pub add: &'static str,
    pub save: &'static str,

    pub characters_title: &'static str,
    pub replace_character: &'static str,
    pub letters: Template,
    pub only_plain_characters: &'static str,
    pub columns_counted: Counted,

    pub clean_with_rule: &'static str,
    pub clean_with_rule_hint: &'static str,
    pub prepare_column: &'static str,
    pub prepare_column_hint: &'static str,
    pub rule_added: Template,
    pub missing_rules: Template,
    pub add_missing_rules: &'static str,
    pub add_missing_rules_hint: &'static str,
    pub new_characters: Counted,
    pub new_characters_hint: &'static str,
    pub look_at_reading: &'static str,
}

impl ReadingTexts {
    pub fn operation(&self, op: &NormalizeOp) -> String {
        let whole = |whole_cell: &bool| {
            if *whole_cell {
                self.whole_cells_only
            } else {
                ""
            }
        };
        match op {
            NormalizeOp::Replace {
                from,
                to,
                whole_cell,
            } if to.is_empty() => {
                format!(
                    "{}{}",
                    self.remove_text.fill(&[&visible(from)]),
                    whole(whole_cell)
                )
            }
            NormalizeOp::Replace {
                from,
                to,
                whole_cell,
            } => format!(
                "{}{}",
                self.replace_with.fill(&[&visible(from), &visible(to)]),
                whole(whole_cell)
            ),
            NormalizeOp::RegexReplace {
                pattern,
                with,
                whole_cell,
            } => format!(
                "{}{}",
                self.replace_pattern.fill(&[pattern, &visible(with)]),
                whole(whole_cell)
            ),
            NormalizeOp::Map(_) => self.map_values.to_string(),
            NormalizeOp::Trim => self.trim.to_string(),
            NormalizeOp::Lowercase => self.lowercase.to_string(),
            NormalizeOp::Uppercase => self.uppercase.to_string(),
            NormalizeOp::NonBreakingSpaces => self.non_breaking_spaces.to_string(),
            NormalizeOp::InvisibleCharacters => self.invisible_characters.to_string(),
            NormalizeOp::ControlCharacters => self.control_characters.to_string(),
            NormalizeOp::CollapseSpaces => self.collapse_spaces.to_string(),
        }
    }

    pub fn scope(&self, scope: &ColumnScope) -> String {
        match scope {
            ColumnScope::AllColumns { except } if except.is_empty() => self.all_columns.into(),
            ColumnScope::AllColumns { except } => self.all_columns_but.fill(&[&except.join(", ")]),
            ColumnScope::Columns(names) => names.join(", "),
        }
    }

    pub fn delimiter_name(&self, byte: u8) -> String {
        match byte {
            b';' => self.semicolon.to_string(),
            b',' => self.comma.to_string(),
            b'\t' => self.tab.to_string(),
            b'|' => self.vertical_bar.to_string(),
            other => char::from(other).to_string(),
        }
    }

    pub fn finding(&self, finding: &ReadingFinding) -> String {
        let count = finding.rows.rows;
        let counted = match &finding.kind {
            FindingKind::ConvertedTwice => &self.converted_twice,
            FindingKind::MixedEncodings => &self.mixed_encodings,
            FindingKind::UnreadableCharacters => &self.unreadable_characters,
            FindingKind::Hidden(HiddenCharacter::NonBreakingSpace) => {
                &self.non_breaking_spaces_found
            }
            FindingKind::Hidden(HiddenCharacter::Invisible) => &self.invisible_characters_found,
            FindingKind::Hidden(HiddenCharacter::Control) => &self.control_characters_found,
            FindingKind::ExtraSpaces => &self.extra_spaces,
            FindingKind::EmptyRowsKept => &self.empty_rows_kept,
            FindingKind::ExtraFields => &self.extra_fields,
            FindingKind::QuoteNotClosed => &self.quote_not_closed,
            FindingKind::RepeatedHeader => &self.repeated_header,
            FindingKind::RuleForMissingColumn(column) => {
                return self.rule_for_missing_column.fill(&[column]);
            }
            FindingKind::OtherDelimiter(delimiter) => {
                return self
                    .other_delimiter
                    .fill(&[&self.delimiter_name(delimiter.byte())]);
            }
        };
        counted.of(count)
    }

    pub fn advice(&self, kind: &FindingKind) -> Option<&'static str> {
        match kind {
            FindingKind::ExtraFields => Some(self.extra_fields_advice),
            FindingKind::QuoteNotClosed => Some(self.quote_not_closed_advice),
            FindingKind::RepeatedHeader => Some(self.repeated_header_advice),
            FindingKind::MixedEncodings => Some(self.mixed_encodings_advice),
            FindingKind::RuleForMissingColumn(_) => Some(self.missing_column_advice),
            _ => None,
        }
    }

    pub fn remedy(&self, remedy: &Remedy) -> String {
        match remedy {
            Remedy::Delimiter(delimiter) => self
                .read_with_delimiter
                .fill(&[&self.delimiter_name(delimiter.byte())]),
            Remedy::Encoding(encoding) => self.read_as.fill(&[&encoding.label()]),
            Remedy::HeaderRow(row) => self.read_names_from.fill(&[row]),
            Remedy::QuotesAsText => self.read_quotes_as_text.to_string(),
            Remedy::LeaveOutEmptyRows => self.leave_out_empty_rows.to_string(),
            Remedy::LeaveOutRowsWithExtraFields => self.leave_out_extra_fields.to_string(),
            Remedy::Rule(op) => format!("{}: {}", self.add_ready_made_rule, self.operation(op)),
        }
    }
}

/// Text as a rule shows it: quoted, with characters that cannot be seen named by code point.
pub fn visible(text: &str) -> String {
    let shown: String = text
        .chars()
        .map(|character| {
            if is_unseen(character) {
                format!("<U+{:04X}>", u32::from(character))
            } else {
                character.to_string()
            }
        })
        .collect();
    format!("\"{shown}\"")
}

/// A character that shows as nothing or as a plain space.
pub fn is_unseen(character: char) -> bool {
    HiddenCharacter::ALL
        .iter()
        .any(|hidden| hidden.includes(character))
        || (character.is_whitespace() && character != ' ')
}

/// The column names of a list, or how many there are when there are more than a few.
pub fn columns_listed(columns: &[&str]) -> String {
    const NAMED: usize = 3;
    if columns.len() <= NAMED {
        columns.join(", ")
    } else {
        texts().reading.columns_counted.of(columns.len())
    }
}
