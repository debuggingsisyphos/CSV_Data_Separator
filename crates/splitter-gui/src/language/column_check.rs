use super::{Counted, Texts};
use splitter_core::{
    CharacterIssue, ColumnSuffixes, Finding, PartKind, ProfileView, Rule, SuggestedAction,
    Suggestion,
};
use std::fmt::Display;

/// A sentence with `{}` where values go, so that each language can put them where it needs.
pub struct Template(pub &'static str);

impl Template {
    pub(super) const GAP: &'static str = "{}";

    pub fn fill(&self, values: &[&dyn Display]) -> String {
        Self::gaps_filled(self.0, values)
    }

    pub(super) fn gaps_filled(text: &str, values: &[&dyn Display]) -> String {
        let mut sentence = String::new();
        for (index, piece) in text.split(Self::GAP).enumerate() {
            if let Some(value) = index.checked_sub(1).and_then(|gap| values.get(gap)) {
                sentence.push_str(&value.to_string());
            }
            sentence.push_str(piece);
        }
        sentence
    }
}

/// One of the three layers of the work: choose a file, judge its columns, split a column's values.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Layer {
    File,
    Column,
    Values,
}

impl Layer {
    pub const ALL: [Self; 3] = [Self::File, Self::Column, Self::Values];

    pub fn number(self) -> usize {
        self as usize + 1
    }
}

/// What the column check (layer 2) says: views of the profile, findings and their answers.
pub struct ColumnCheckTexts {
    pub layer_file: &'static str,
    pub layer_column: &'static str,
    pub layer_values: &'static str,
    pub layer_file_hint: &'static str,
    pub layer_column_hint: &'static str,
    pub layer_values_hint: &'static str,
    pub can_be_split: &'static str,
    pub nothing_to_split: &'static str,
    pub choose_a_file: &'static str,
    pub choose_a_column: &'static str,

    pub suggestions: Counted,
    pub look_again: &'static str,
    pub look_again_hint: &'static str,
    pub to_check: &'static str,
    pub reading: &'static str,
    pub reading_hint: &'static str,
    pub reading_column: &'static str,
    pub column_summary: Template,

    pub values_title: &'static str,
    pub all_rows: Template,
    pub rows_of: Template,
    pub visible_rows: Template,
    pub show_all_rows: &'static str,
    pub clear_filter_hint: &'static str,
    pub empty_value: &'static str,
    pub no_row_matches: &'static str,
    pub whitespace_hint: &'static str,

    pub previous_view: &'static str,
    pub next_view: &'static str,
    pub view_number: Template,
    pub views_seen: Template,
    pub click_to_filter: &'static str,
    pub shapes: &'static str,
    pub distribution: &'static str,
    pub positions: &'static str,
    pub frequent_values: &'static str,
    pub characters: &'static str,
    pub parts: &'static str,
    pub spellings: &'static str,
    pub lengths: &'static str,
    pub shapes_legend: &'static str,
    pub distribution_legend: Template,
    pub smallest: &'static str,
    pub lower_quartile: &'static str,
    pub median: &'static str,
    pub upper_quartile: &'static str,
    pub largest: &'static str,
    pub unreadable_values: Counted,
    pub outliers: Counted,
    pub zero_amounts: Counted,
    pub positions_legend: &'static str,
    pub positions_cluster: Template,
    pub positions_spread: &'static str,
    pub positions_none: &'static str,
    pub first_row: &'static str,
    pub block_hint: Template,
    pub frequent_legend: &'static str,
    pub no_repeated_value: &'static str,
    pub characters_legend: &'static str,
    pub none: &'static str,
    pub values: Counted,
    pub show: &'static str,
    pub leading_space: &'static str,
    pub trailing_space: &'static str,
    pub double_space: &'static str,
    pub no_break_space: &'static str,
    pub control_character: &'static str,
    pub encoding_damage: &'static str,
    pub delimiter_inside: Template,
    pub parts_legend: &'static str,
    pub parts_per_value: Template,
    pub word: &'static str,
    pub number_with_digits: Template,
    pub separated_number: &'static str,
    pub number_with_suffix: &'static str,
    pub code: &'static str,
    pub symbols: &'static str,
    pub bracketed: &'static str,
    pub spellings_legend: &'static str,
    pub spellings_none: &'static str,
    pub lengths_legend: &'static str,
    pub lengths_summary: Template,
    pub length_hint: Template,

    pub suggestions_title: &'static str,
    pub suggestions_note: &'static str,
    pub weaker_suggestions: Counted,
    pub nothing_found: &'static str,
    pub add: &'static str,
    pub add_hint: &'static str,
    pub undo_added_hint: &'static str,
    pub add_to_reading: Template,
    pub add_to_values: Template,
    pub added_to_reading: Template,
    pub added_to_values: Template,
    pub runs_before_splitting: &'static str,
    pub runs_in_splitting: &'static str,
    pub see: &'static str,
    pub see_hint: &'static str,
    pub rare_shapes_finding: Counted,
    pub rare_shapes_cluster: Template,
    pub zero_amounts_finding: Counted,
    pub zero_amounts_detail: &'static str,
    pub same_as_other_column_finding: Counted,
    pub spelling_variants_finding: Counted,
    pub extra_whitespace_finding: Counted,
    pub bracketed_tail_finding: Counted,
    pub placeholders_finding: Counted,
    pub own_column: Template,
    pub treat_as_empty: &'static str,
    pub leave_out_of_leftover: &'static str,
    pub unify_spelling: &'static str,
    pub clean_spaces: &'static str,
    pub note_suffix: &'static str,
    pub bracketed_suffix: &'static str,

    pub stays_as_it_is: &'static str,
    pub several_parts: &'static str,
    pub splitting_started: &'static str,
    pub go_to_values: &'static str,
    pub go_to_values_hint: &'static str,
    pub keep_and_next: &'static str,
    pub keep_and_next_hint: &'static str,
    pub do_not_split: &'static str,
    pub split_anyway: &'static str,
    pub expect_shapes: Template,
    pub expect_shapes_hint: &'static str,
}

impl ColumnCheckTexts {
    pub fn layer(&self, layer: Layer) -> (&'static str, &'static str) {
        match layer {
            Layer::File => (self.layer_file, self.layer_file_hint),
            Layer::Column => (self.layer_column, self.layer_column_hint),
            Layer::Values => (self.layer_values, self.layer_values_hint),
        }
    }

    pub fn view(&self, view: ProfileView) -> &'static str {
        match view {
            ProfileView::Shapes => self.shapes,
            ProfileView::Distribution => self.distribution,
            ProfileView::Positions => self.positions,
            ProfileView::FrequentValues => self.frequent_values,
            ProfileView::Characters => self.characters,
            ProfileView::Parts => self.parts,
            ProfileView::Spellings => self.spellings,
            ProfileView::Lengths => self.lengths,
        }
    }

    pub fn issue(&self, issue: CharacterIssue) -> String {
        match issue {
            CharacterIssue::LeadingSpace => self.leading_space.to_string(),
            CharacterIssue::TrailingSpace => self.trailing_space.to_string(),
            CharacterIssue::DoubleSpace => self.double_space.to_string(),
            CharacterIssue::NoBreakSpace => self.no_break_space.to_string(),
            CharacterIssue::ControlCharacter => self.control_character.to_string(),
            CharacterIssue::EncodingDamage => self.encoding_damage.to_string(),
            CharacterIssue::Delimiter(delimiter) => self.delimiter_inside.fill(&[&delimiter]),
        }
    }

    pub fn part(&self, kind: PartKind) -> String {
        match kind {
            PartKind::Word => self.word.to_string(),
            PartKind::Number { digits } => self.number_with_digits.fill(&[&digits]),
            PartKind::SeparatedNumber => self.separated_number.to_string(),
            PartKind::NumberWithSuffix => self.number_with_suffix.to_string(),
            PartKind::Code => self.code.to_string(),
            PartKind::Symbols => self.symbols.to_string(),
            PartKind::Bracketed => self.bracketed.to_string(),
        }
    }

    /// What a rule found, as one sentence about the rows it found it in.
    pub fn finding(
        &self,
        finding: &Finding,
        rows: &[usize],
        number: impl Fn(usize) -> String,
    ) -> String {
        let count = rows.len();
        match finding {
            Finding::RareShapes { cluster, .. } => {
                let found = self.rare_shapes_finding.of(count);
                match cluster {
                    Some(block) => {
                        let inside = rows.iter().filter(|row| block.contains(row)).count();
                        let place = self.rare_shapes_cluster.fill(&[
                            &number(inside),
                            &number(block.start + 1),
                            &number(block.end),
                        ]);
                        format!("{found}{place}")
                    }
                    None => found,
                }
            }
            Finding::ZeroAmounts { .. } => self.zero_amounts_finding.of(count),
            Finding::SameAsOtherColumn { other, kind, .. } => self
                .same_as_other_column_finding
                .fill(count, &[&self.part(*kind), other]),
            Finding::SpellingVariants { .. } => self.spelling_variants_finding.of(count),
            Finding::ExtraWhitespace => self.extra_whitespace_finding.of(count),
            Finding::BracketedTail => self.bracketed_tail_finding.of(count),
            Finding::Placeholders { .. } => self.placeholders_finding.of(count),
        }
    }

    /// What a click on the suggestion adds, its new columns named in this language.
    pub fn suggested_action(&self, suggestion: &Suggestion, column: &str) -> SuggestedAction {
        let suffixes = ColumnSuffixes {
            note: self.note_suffix.to_string(),
            bracketed: self.bracketed_suffix.to_string(),
        };
        suggestion.action(column, &suffixes)
    }

    /// What taking a rule's suggestion does.
    pub fn action(&self, rule: Rule, column: &str) -> String {
        match rule {
            Rule::RareShapes => self
                .own_column
                .fill(&[&format!("{column} {}", self.note_suffix)]),
            Rule::BracketedTail => self
                .own_column
                .fill(&[&format!("{column} {}", self.bracketed_suffix)]),
            Rule::ZeroAmounts | Rule::Placeholders => self.treat_as_empty.to_string(),
            Rule::SameAsOtherColumn => self.leave_out_of_leftover.to_string(),
            Rule::SpellingVariants => self.unify_spelling.to_string(),
            Rule::ExtraWhitespace => self.clean_spaces.to_string(),
        }
    }
}

impl Texts {
    const DIGITS_PER_GROUP: usize = 3;

    /// A whole number with the language's thousands separator: 2,418 or 2.418.
    pub fn number(&self, number: usize) -> String {
        let digits = number.to_string();
        let groups: Vec<&str> = digits
            .as_bytes()
            .rchunks(Self::DIGITS_PER_GROUP)
            .rev()
            .map(|group| std::str::from_utf8(group).expect("digits are ASCII"))
            .collect();
        groups.join(&self.thousands_separator.to_string())
    }
}
