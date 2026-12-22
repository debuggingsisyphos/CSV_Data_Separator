use splitter_core::Span;

/// The components of a regex in reading order. Unlike the regex engine it also reads a pattern
/// that is still being typed, and says which of its brackets have no partner.
pub struct RegexOutline {
    parts: Vec<RegexPart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegexPart {
    pub span: Span,
    pub kind: RegexPartKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegexPartKind {
    Literal,
    EscapedLiteral,
    SetMembers,
    Characters(CharacterKind),
    Position(PositionKind),
    Repetition(Repetition),
    Alternative,
    IgnoreCase,
    Options,
    UnknownEscape,
    Bracket(Bracket),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterKind {
    Any,
    Digit,
    NoDigit,
    Space,
    NoSpace,
    WordCharacter,
    NoWordCharacter,
    LineBreak,
    Tab,
    WithCode,
    NamedClass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionKind {
    TextStart,
    TextEnd,
    WordEdge,
    NoWordEdge,
    WordStart,
    WordEnd,
    NoWordBefore,
    NoWordAfter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repetition {
    pub least: usize,
    pub most: Option<usize>,
    pub as_few_as_possible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bracket {
    pub role: BracketRole,
    pub side: BracketSide,
    pub depth: usize,
    /// The index of the part that is the other bracket of the pair.
    pub partner: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BracketRole {
    NumberedGroup(usize),
    PlainGroup,
    LookAround,
    Set,
    ExcludingSet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BracketSide {
    Opening,
    Closing,
}

impl RegexOutline {
    pub fn of(pattern: &str) -> Self {
        let mut reader = RegexReader::new(pattern);
        reader.read();
        Self {
            parts: reader.parts,
        }
    }

    pub fn parts(&self) -> &[RegexPart] {
        &self.parts
    }

    pub fn part_at(&self, position: usize) -> Option<&RegexPart> {
        self.parts.iter().find(|part| part.span.contains(&position))
    }

    /// The brackets of the pair the cursor touches, the bracket after the cursor first.
    pub fn pair_beside(&self, cursor: usize) -> Option<[&RegexPart; 2]> {
        let starts_there = |part: &&RegexPart| part.span.start == cursor;
        let ends_there = |part: &&RegexPart| part.span.end == cursor;
        let mut brackets = self.parts.iter().filter(|part| part.bracket().is_some());
        let touched = brackets
            .clone()
            .find(starts_there)
            .or_else(|| brackets.find(ends_there))?;
        Some([touched, self.partner_of(touched)?])
    }

    /// The part itself, or everything between a bracket and its partner.
    pub fn extent_of(&self, part: &RegexPart) -> Span {
        match self.partner_of(part) {
            Some(partner) => {
                part.span.start.min(partner.span.start)..part.span.end.max(partner.span.end)
            }
            None => part.span.clone(),
        }
    }

    fn partner_of(&self, part: &RegexPart) -> Option<&RegexPart> {
        self.parts.get(part.bracket()?.partner?)
    }
}

impl RegexPart {
    pub fn bracket(&self) -> Option<&Bracket> {
        match &self.kind {
            RegexPartKind::Bracket(bracket) => Some(bracket),
            _ => None,
        }
    }

    /// Whether the regex cannot work because of this part.
    pub fn is_wrong(&self) -> bool {
        match &self.kind {
            RegexPartKind::UnknownEscape => true,
            RegexPartKind::Bracket(bracket) => {
                bracket.partner.is_none() || bracket.role == BracketRole::LookAround
            }
            _ => false,
        }
    }
}

impl BracketRole {
    fn is_set(self) -> bool {
        matches!(self, Self::Set | Self::ExcludingSet)
    }
}

impl Repetition {
    /// Reads `{3}`, `{3,}` or `{3,5}` at the start of the text, with its length.
    fn counted(text: &str) -> Option<(Self, usize)> {
        let (counts, _) = text.strip_prefix('{')?.split_once('}')?;
        let (least, most) = match counts.split_once(',') {
            None => (counts.parse().ok()?, Some(counts.parse().ok()?)),
            Some((least, "")) => (least.parse().ok()?, None),
            Some((least, most)) => (least.parse().ok()?, Some(most.parse().ok()?)),
        };
        let repetition = Self {
            least,
            most,
            as_few_as_possible: false,
        };
        Some((repetition, "{".len() + counts.len() + "}".len()))
    }
}

struct RegexReader<'a> {
    pattern: &'a str,
    position: usize,
    parts: Vec<RegexPart>,
    open_brackets: Vec<usize>,
    numbered_groups: usize,
}

impl<'a> RegexReader<'a> {
    const LOOK_AROUNDS: [&'static str; 4] = ["(?=", "(?!", "(?<=", "(?<!"];
    const NAMED_GROUPS: [&'static str; 2] = ["(?P<", "(?<"];
    const SHORT_CODE_DIGITS: usize = 2;
    const UNICODE_CODE_DIGITS: usize = 4;
    const LONG_UNICODE_CODE_DIGITS: usize = 8;
    const SHORT_CLASS_LETTERS: usize = 1;

    fn new(pattern: &'a str) -> Self {
        Self {
            pattern,
            position: 0,
            parts: Vec::new(),
            open_brackets: Vec::new(),
            numbered_groups: 0,
        }
    }

    fn read(&mut self) {
        while let Some(next) = self.rest().chars().next() {
            if self.is_in_set() {
                self.read_in_set(next);
            } else {
                self.read_outside_sets(next);
            }
        }
    }

    fn rest(&self) -> &'a str {
        &self.pattern[self.position..]
    }

    fn is_in_set(&self) -> bool {
        self.innermost_bracket()
            .is_some_and(|bracket| bracket.role.is_set())
    }

    fn innermost_bracket(&self) -> Option<&Bracket> {
        self.parts[*self.open_brackets.last()?].bracket()
    }

    fn read_outside_sets(&mut self, next: char) {
        match next {
            '\\' => self.read_escape(),
            '[' => self.open_set(),
            '(' => self.read_group_start(),
            ')' => self.close_bracket(BracketRole::PlainGroup),
            '.' => self.add_symbol(next, RegexPartKind::Characters(CharacterKind::Any)),
            '^' => self.add_symbol(next, RegexPartKind::Position(PositionKind::TextStart)),
            '$' => self.add_symbol(next, RegexPartKind::Position(PositionKind::TextEnd)),
            '|' => self.add_symbol(next, RegexPartKind::Alternative),
            '?' => self.read_repetition(0, Some(1)),
            '*' => self.read_repetition(0, None),
            '+' => self.read_repetition(1, None),
            '{' => match Repetition::counted(self.rest()) {
                Some((repetition, length)) => self.add_repetition(repetition, length),
                None => self.add_symbol(next, RegexPartKind::Literal),
            },
            _ => self.add_symbol(next, RegexPartKind::Literal),
        }
    }

    fn read_in_set(&mut self, next: char) {
        match next {
            '\\' => self.read_escape(),
            ']' => self.close_bracket(BracketRole::Set),
            '[' => match self.named_class_length() {
                Some(length) => {
                    self.add(length, RegexPartKind::Characters(CharacterKind::NamedClass));
                }
                None => self.open_set(),
            },
            _ => self.add_symbol(next, RegexPartKind::SetMembers),
        }
    }

    /// The length of a class such as `[:alpha:]`, which only exists inside a set.
    fn named_class_length(&self) -> Option<usize> {
        let (name, _) = self.rest().strip_prefix("[:")?.split_once(":]")?;
        let letters = name.strip_prefix('^').unwrap_or(name);
        letters
            .chars()
            .all(char::is_alphabetic)
            .then_some("[:".len() + name.len() + ":]".len())
    }

    fn add_symbol(&mut self, symbol: char, kind: RegexPartKind) {
        self.add(symbol.len_utf8(), kind);
    }

    /// Adds the next part; plain characters in a row become one part.
    fn add(&mut self, length: usize, kind: RegexPartKind) {
        let end = self.position + length;
        let is_plain = matches!(kind, RegexPartKind::Literal | RegexPartKind::SetMembers);
        match self.parts.last_mut() {
            Some(last) if is_plain && last.kind == kind => last.span.end = end,
            _ => self.parts.push(RegexPart {
                span: self.position..end,
                kind,
            }),
        }
        self.position = end;
    }

    fn read_repetition(&mut self, least: usize, most: Option<usize>) {
        let repetition = Repetition {
            least,
            most,
            as_few_as_possible: false,
        };
        self.add_repetition(repetition, "+".len());
    }

    fn add_repetition(&mut self, repetition: Repetition, length: usize) {
        let as_few_as_possible = self.rest()[length..].starts_with('?');
        let length = if as_few_as_possible {
            length + "?".len()
        } else {
            length
        };
        self.add(
            length,
            RegexPartKind::Repetition(Repetition {
                as_few_as_possible,
                ..repetition
            }),
        );
    }

    fn open_set(&mut self) {
        if self.rest().starts_with("[^") {
            self.open_bracket("[^".len(), BracketRole::ExcludingSet);
        } else {
            self.open_bracket("[".len(), BracketRole::Set);
        }
        let first_member_is_a_bracket = self.rest().starts_with(']');
        if first_member_is_a_bracket {
            self.add_symbol(']', RegexPartKind::SetMembers);
        }
    }

    fn read_group_start(&mut self) {
        let rest = self.rest();
        let starts_with = |start: &&str| rest.starts_with(*start);
        if let Some(start) = Self::LOOK_AROUNDS.into_iter().find(starts_with) {
            self.open_bracket(start.len(), BracketRole::LookAround);
        } else if let Some(start) = Self::NAMED_GROUPS.into_iter().find(starts_with) {
            let name_end = rest.find('>').map(|end| end + ">".len());
            self.open_numbered_group(name_end.unwrap_or(start.len()));
        } else if let Some(options_and_more) = rest.strip_prefix("(?") {
            self.read_options(options_and_more);
        } else {
            self.open_numbered_group("(".len());
        }
    }

    /// Reads `(?i)`, which holds from here on, or the start of a group such as `(?:` or `(?i:`.
    fn read_options(&mut self, options_and_more: &str) {
        let options_length = options_and_more
            .find(|character: char| !character.is_alphabetic() && character != '-')
            .unwrap_or(options_and_more.len());
        let (options, more) = options_and_more.split_at(options_length);
        let length = "(?".len() + options_length;
        match more.chars().next() {
            Some(')') if options == "i" => {
                self.add(length + ")".len(), RegexPartKind::IgnoreCase);
            }
            Some(')') => self.add(length + ")".len(), RegexPartKind::Options),
            Some(':') => self.open_bracket(length + ":".len(), BracketRole::PlainGroup),
            _ => self.open_bracket(length, BracketRole::PlainGroup),
        }
    }

    fn open_numbered_group(&mut self, length: usize) {
        self.numbered_groups += 1;
        self.open_bracket(length, BracketRole::NumberedGroup(self.numbered_groups));
    }

    fn open_bracket(&mut self, length: usize, role: BracketRole) {
        let bracket = Bracket {
            role,
            side: BracketSide::Opening,
            depth: self.open_brackets.len(),
            partner: None,
        };
        self.open_brackets.push(self.parts.len());
        self.add(length, RegexPartKind::Bracket(bracket));
    }

    fn close_bracket(&mut self, role_without_partner: BracketRole) {
        let closing_index = self.parts.len();
        let opening_index = self.open_brackets.pop();
        let opening = opening_index.and_then(|index| match &mut self.parts[index].kind {
            RegexPartKind::Bracket(bracket) => {
                bracket.partner = Some(closing_index);
                Some(*bracket)
            }
            _ => None,
        });
        let closing = Bracket {
            role: opening.map_or(role_without_partner, |bracket| bracket.role),
            side: BracketSide::Closing,
            depth: self.open_brackets.len(),
            partner: opening_index,
        };
        self.add(")".len(), RegexPartKind::Bracket(closing));
    }

    fn read_escape(&mut self) {
        let mut characters = self.rest().chars();
        characters.next();
        let Some(escaped) = characters.next() else {
            self.add("\\".len(), RegexPartKind::UnknownEscape);
            return;
        };
        let argument = Self::escape_argument(escaped, characters.as_str());
        let kind = match escaped {
            'd' => RegexPartKind::Characters(CharacterKind::Digit),
            'D' => RegexPartKind::Characters(CharacterKind::NoDigit),
            's' => RegexPartKind::Characters(CharacterKind::Space),
            'S' => RegexPartKind::Characters(CharacterKind::NoSpace),
            'w' => RegexPartKind::Characters(CharacterKind::WordCharacter),
            'W' => RegexPartKind::Characters(CharacterKind::NoWordCharacter),
            'n' => RegexPartKind::Characters(CharacterKind::LineBreak),
            't' => RegexPartKind::Characters(CharacterKind::Tab),
            'a' | 'f' | 'r' | 'v' | 'x' | 'u' | 'U' => {
                RegexPartKind::Characters(CharacterKind::WithCode)
            }
            'p' | 'P' => RegexPartKind::Characters(CharacterKind::NamedClass),
            'A' => RegexPartKind::Position(PositionKind::TextStart),
            'z' => RegexPartKind::Position(PositionKind::TextEnd),
            'B' => RegexPartKind::Position(PositionKind::NoWordEdge),
            '<' => RegexPartKind::Position(PositionKind::WordStart),
            '>' => RegexPartKind::Position(PositionKind::WordEnd),
            'b' => RegexPartKind::Position(match argument {
                "{start}" => PositionKind::WordStart,
                "{end}" => PositionKind::WordEnd,
                "{start-half}" => PositionKind::NoWordBefore,
                "{end-half}" => PositionKind::NoWordAfter,
                _ => PositionKind::WordEdge,
            }),
            _ if escaped.is_alphanumeric() => RegexPartKind::UnknownEscape,
            _ => RegexPartKind::EscapedLiteral,
        };
        self.add("\\".len() + escaped.len_utf8() + argument.len(), kind);
    }

    /// What belongs to an escape after its letter: `{start-half}`, `{L}` or the digits of a code.
    fn escape_argument(escaped: char, text: &str) -> &str {
        let plain_length = match escaped {
            'x' => Self::SHORT_CODE_DIGITS,
            'u' => Self::UNICODE_CODE_DIGITS,
            'U' => Self::LONG_UNICODE_CODE_DIGITS,
            'p' | 'P' => Self::SHORT_CLASS_LETTERS,
            'b' => 0,
            _ => return "",
        };
        let braced = text
            .find('}')
            .map(|end| &text[..end + "}".len()])
            .filter(|braced| braced.starts_with('{'));
        let repeats_the_word_edge = escaped == 'b' && Repetition::counted(text).is_some();
        match braced {
            Some(braced) if !repeats_the_word_edge => braced,
            _ => {
                let end = text
                    .char_indices()
                    .take(plain_length)
                    .take_while(|(_, character)| character.is_alphanumeric())
                    .last()
                    .map_or(0, |(start, character)| start + character.len_utf8());
                &text[..end]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    const PATTERNS: [&str; 12] = [
        r"(?i)\b{start-half}(\d+(?:[.,]\d+)?)\s?GHz\b{end-half}",
        r"^[^,]+,\s*(?P<Marke>[A-ZÄÖÜ][\w-]+)",
        r"(?:ohne|kein(?:e[nr]?)?)\s+Kühler",
        r"[]a)(]+(x)",
        r"[^]a]{2,3}?|\(\)\[\]",
        r"[[:alpha:]&&[^aeiou]]\p{L}\pN\x41\x{1F600}",
        r"((a)(b(c)))\d{3}\D{2,}",
        r"\A(?<Wert>.*?)\z",
        r"(?i:abc)(?s-m)é.",
        r"\b{2}\<a\>\B",
        r"[\]\[]+[-]x]",
        r"[a[b]c](d)]",
    ];
    const BRACKET_ERRORS: [&str; 3] = [
        "unclosed group",
        "unopened group",
        "unclosed character class",
    ];

    /// Every pattern, cut off after each character and with each character left out.
    fn patterns_while_typing() -> impl Iterator<Item = String> {
        PATTERNS.into_iter().flat_map(|pattern| {
            let cuts = pattern.char_indices().flat_map(move |(start, character)| {
                let after = start + character.len_utf8();
                [
                    pattern[..start].to_string(),
                    format!("{}{}", &pattern[..start], &pattern[after..]),
                ]
            });
            cuts.chain([pattern.to_string()])
        })
    }

    fn has_wrong_part(pattern: &str) -> bool {
        RegexOutline::of(pattern)
            .parts()
            .iter()
            .any(RegexPart::is_wrong)
    }

    fn kinds(pattern: &str) -> Vec<RegexPartKind> {
        let outline = RegexOutline::of(pattern);
        outline.parts.into_iter().map(|part| part.kind).collect()
    }

    #[test]
    fn brackets_are_judged_as_the_regex_engine_does() {
        for pattern in patterns_while_typing() {
            match Regex::new(&pattern) {
                Ok(_) => assert!(!has_wrong_part(&pattern), "{pattern} is valid"),
                Err(error) => {
                    let message = error.to_string();
                    if BRACKET_ERRORS.iter().any(|kind| message.contains(kind)) {
                        assert!(has_wrong_part(&pattern), "{pattern}: {message}");
                    }
                }
            }
        }
    }

    #[test]
    fn groups_are_numbered_as_the_regex_engine_does() {
        for pattern in patterns_while_typing() {
            let Ok(regex) = Regex::new(&pattern) else {
                continue;
            };
            let highest = kinds(&pattern)
                .into_iter()
                .filter_map(|kind| match kind {
                    RegexPartKind::Bracket(Bracket {
                        role: BracketRole::NumberedGroup(number),
                        ..
                    }) => Some(number),
                    _ => None,
                })
                .max()
                .unwrap_or_default();
            assert_eq!(regex.captures_len(), highest + 1, "{pattern}");
        }
    }

    #[test]
    fn the_parts_cover_the_whole_pattern() {
        for pattern in patterns_while_typing() {
            let covered: String = RegexOutline::of(&pattern)
                .parts()
                .iter()
                .map(|part| &pattern[part.span.clone()])
                .collect();
            assert_eq!(covered, pattern);
        }
    }

    #[test]
    fn the_cursor_finds_the_pair_from_either_bracket() {
        let pattern = "a(b[c])";
        let outline = RegexOutline::of(pattern);
        for (cursor, extent) in [(1, "(b[c])"), (7, "(b[c])"), (3, "[c]"), (6, "(b[c])")] {
            let [touched, _] = outline.pair_beside(cursor).unwrap();
            assert_eq!(&pattern[outline.extent_of(touched)], extent);
        }
        assert!(outline.pair_beside(0).is_none());
        assert!(RegexOutline::of("(a").pair_beside(0).is_none());
    }

    #[test]
    fn look_around_and_back_references_are_marked_as_wrong() {
        for pattern in ["a(?=b)", "a(?!b)", "(?<=a)b", "(?<!a)b", r"(a)\1"] {
            assert!(Regex::new(pattern).is_err());
            assert!(has_wrong_part(pattern));
        }
    }

    #[test]
    fn repetitions_are_read_with_their_counts() {
        let repetition = |least, most, as_few_as_possible| {
            RegexPartKind::Repetition(Repetition {
                least,
                most,
                as_few_as_possible,
            })
        };
        assert_eq!(kinds("a?")[1], repetition(0, Some(1), false));
        assert_eq!(kinds("a+?")[1], repetition(1, None, true));
        assert_eq!(kinds("a{2}")[1], repetition(2, Some(2), false));
        assert_eq!(kinds("a{2,}")[1], repetition(2, None, false));
        assert_eq!(kinds("a{2,5}?")[1], repetition(2, Some(5), true));
    }
}
