use super::Template;
use crate::regex_outline::{
    Bracket, BracketRole, BracketSide, CharacterKind, PositionKind, RegexPart, RegexPartKind,
    Repetition,
};

/// What the components of a regex do, in one language.
pub struct RegexTexts {
    pub literal: &'static str,
    pub escaped_literal: &'static str,
    pub set_members: &'static str,
    pub alternative: &'static str,
    pub ignore_case: &'static str,
    pub options: &'static str,
    pub unknown_escape: &'static str,

    pub any_character: &'static str,
    pub digit: &'static str,
    pub no_digit: &'static str,
    pub space: &'static str,
    pub no_space: &'static str,
    pub word_character: &'static str,
    pub no_word_character: &'static str,
    pub line_break: &'static str,
    pub tab: &'static str,
    pub character_with_code: &'static str,
    pub named_class: &'static str,

    pub text_start: &'static str,
    pub text_end: &'static str,
    pub word_edge: &'static str,
    pub no_word_edge: &'static str,
    pub word_start: &'static str,
    pub word_end: &'static str,
    pub no_word_before: &'static str,
    pub no_word_after: &'static str,

    pub optional: &'static str,
    pub any_times: &'static str,
    pub once_or_more: &'static str,
    pub exactly_times: Template,
    pub at_least_times: Template,
    pub between_times: Template,
    pub as_few_as_possible: Template,

    pub value_group: Template,
    pub numbered_group: Template,
    pub plain_group: &'static str,
    pub look_around: &'static str,
    pub set: &'static str,
    pub excluding_set: &'static str,
    pub never_closed: &'static str,
    pub never_opened: &'static str,
}

impl RegexTexts {
    pub fn explanation(&self, part: &RegexPart, value_group: Option<usize>) -> String {
        match &part.kind {
            RegexPartKind::Literal => self.literal.to_string(),
            RegexPartKind::EscapedLiteral => self.escaped_literal.to_string(),
            RegexPartKind::SetMembers => self.set_members.to_string(),
            RegexPartKind::Alternative => self.alternative.to_string(),
            RegexPartKind::IgnoreCase => self.ignore_case.to_string(),
            RegexPartKind::Options => self.options.to_string(),
            RegexPartKind::UnknownEscape => self.unknown_escape.to_string(),
            RegexPartKind::Characters(kind) => self.characters(*kind).to_string(),
            RegexPartKind::Position(kind) => self.position(*kind).to_string(),
            RegexPartKind::Repetition(repetition) => self.repetition(*repetition),
            RegexPartKind::Bracket(bracket) => self.bracket(*bracket, value_group),
        }
    }

    fn characters(&self, kind: CharacterKind) -> &'static str {
        match kind {
            CharacterKind::Any => self.any_character,
            CharacterKind::Digit => self.digit,
            CharacterKind::NoDigit => self.no_digit,
            CharacterKind::Space => self.space,
            CharacterKind::NoSpace => self.no_space,
            CharacterKind::WordCharacter => self.word_character,
            CharacterKind::NoWordCharacter => self.no_word_character,
            CharacterKind::LineBreak => self.line_break,
            CharacterKind::Tab => self.tab,
            CharacterKind::WithCode => self.character_with_code,
            CharacterKind::NamedClass => self.named_class,
        }
    }

    fn position(&self, kind: PositionKind) -> &'static str {
        match kind {
            PositionKind::TextStart => self.text_start,
            PositionKind::TextEnd => self.text_end,
            PositionKind::WordEdge => self.word_edge,
            PositionKind::NoWordEdge => self.no_word_edge,
            PositionKind::WordStart => self.word_start,
            PositionKind::WordEnd => self.word_end,
            PositionKind::NoWordBefore => self.no_word_before,
            PositionKind::NoWordAfter => self.no_word_after,
        }
    }

    fn repetition(&self, repetition: Repetition) -> String {
        let least = repetition.least;
        let times = match (least, repetition.most) {
            (0, Some(1)) => self.optional.to_string(),
            (0, None) => self.any_times.to_string(),
            (1, None) => self.once_or_more.to_string(),
            (_, None) => self.at_least_times.fill(&[&least]),
            (_, Some(most)) if most == least => self.exactly_times.fill(&[&least]),
            (_, Some(most)) => self.between_times.fill(&[&least, &most]),
        };
        if repetition.as_few_as_possible {
            self.as_few_as_possible.fill(&[&times])
        } else {
            times
        }
    }

    fn bracket(&self, bracket: Bracket, value_group: Option<usize>) -> String {
        if bracket.role == BracketRole::LookAround {
            return self.look_around.to_string();
        }
        if bracket.partner.is_none() {
            return match bracket.side {
                BracketSide::Opening => self.never_closed.to_string(),
                BracketSide::Closing => self.never_opened.to_string(),
            };
        }
        match bracket.role {
            BracketRole::NumberedGroup(number) if value_group == Some(number) => {
                self.value_group.fill(&[&number])
            }
            BracketRole::NumberedGroup(number) => self.numbered_group.fill(&[&number]),
            BracketRole::PlainGroup => self.plain_group.to_string(),
            BracketRole::LookAround => self.look_around.to_string(),
            BracketRole::Set => self.set.to_string(),
            BracketRole::ExcludingSet => self.excluding_set.to_string(),
        }
    }
}
