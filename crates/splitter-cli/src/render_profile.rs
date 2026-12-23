use crate::render::{LabeledWrite, VALUE_SEPARATOR, counts, percent};
use console::style;
use splitter_core::{
    CharacterIssue, ColumnProfile, ColumnSuffixes, Finding, PartKind, ProfileView, SuggestedAction,
    Suggestion, Suggestions,
};
use std::fmt;

const SHAPES_SHOWN: usize = 10;
const VALUES_SHOWN: usize = 10;
const FINDING_MARK: &str = "!";
const QUIET_MARK: &str = " ";

/// The column profile and its suggestions as text, for `splitter profile`.
pub struct ProfileReport<'a> {
    pub profile: &'a ColumnProfile,
    pub suggestions: &'a Suggestions,
}

impl fmt::Display for ProfileReport<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let profile = self.profile;
        formatter.writeln_labeled("Column", profile.column())?;
        formatter.writeln_labeled(
            "Rows",
            format!("{} ({} filled)", profile.rows(), profile.filled_rows()),
        )?;
        for view in profile.views() {
            let mark = if profile.has_findings(view) {
                FINDING_MARK
            } else {
                QUIET_MARK
            };
            writeln!(formatter)?;
            writeln!(
                formatter,
                "{} {}",
                style(mark).yellow(),
                style(view_name(view)).bold()
            )?;
            self.view(formatter, view)?;
        }
        writeln!(formatter)?;
        self.suggestions(formatter)
    }
}

impl ProfileReport<'_> {
    fn view(&self, formatter: &mut fmt::Formatter<'_>, view: ProfileView) -> fmt::Result {
        let profile = self.profile;
        match view {
            ProfileView::Shapes => {
                let shapes = profile.shapes();
                let shown: Vec<_> = shapes
                    .counts()
                    .iter()
                    .take(SHAPES_SHOWN)
                    .map(|count| (count, count.shape.compact_display()))
                    .collect();
                let width = shown
                    .iter()
                    .map(|(_, shape)| shape.chars().count())
                    .max()
                    .unwrap_or_default();
                for (count, shape) in shown {
                    let is_rare = shapes.rare().any(|rare| rare.shape == count.shape);
                    writeln!(
                        formatter,
                        "  {}{shape:<width$} {:>7}  {}",
                        if is_rare { FINDING_MARK } else { QUIET_MARK },
                        count.row_count(),
                        percent(shapes.share(count))
                    )?;
                }
                Ok(())
            }
            ProfileView::Distribution => {
                let Some(amounts) = profile.amounts() else {
                    return Ok(());
                };
                let quartiles = amounts.quartiles();
                writeln!(
                    formatter,
                    "  smallest {} · lower quartile {} · median {} · upper quartile {} · largest {}",
                    amounts.smallest(),
                    quartiles.lower,
                    quartiles.median,
                    quartiles.upper,
                    amounts.largest()
                )?;
                writeln!(
                    formatter,
                    "  zeros {} · outliers {} · not a readable number {}",
                    amounts.zero_rows(),
                    amounts.outlier_rows(),
                    amounts.unreadable_rows()
                )
            }
            ProfileView::Positions => {
                let positions = profile.positions();
                match positions.cluster() {
                    _ if positions.marked_rows() == 0 => {
                        writeln!(formatter, "  no rare shapes to place")
                    }
                    Some(rows) => writeln!(
                        formatter,
                        "  {} rows with rare shapes, most in rows {}–{}",
                        positions.marked_rows(),
                        rows.start + 1,
                        rows.end
                    ),
                    None => writeln!(
                        formatter,
                        "  {} rows with rare shapes, spread over the file",
                        positions.marked_rows()
                    ),
                }
            }
            ProfileView::FrequentValues => {
                let frequent = profile.frequent();
                writeln!(formatter, "  {} distinct", frequent.distinct())?;
                writeln!(formatter, "  {}", counts(frequent.top(), VALUES_SHOWN))?;
                if !frequent.placeholders().is_empty() {
                    writeln!(
                        formatter,
                        "  placeholders: {}",
                        counts(frequent.placeholders(), VALUES_SHOWN)
                    )?;
                }
                Ok(())
            }
            ProfileView::Characters => {
                for &(issue, rows) in profile.characters().checks() {
                    let mark = if rows > 0 { FINDING_MARK } else { QUIET_MARK };
                    writeln!(formatter, "  {mark}{:<28} {rows:>7}", issue_name(issue))?;
                }
                Ok(())
            }
            ProfileView::Parts => {
                let parts = profile.parts();
                writeln!(
                    formatter,
                    "  {:.1} parts per value",
                    parts.parts_per_value()
                )?;
                for count in parts.counts() {
                    let mark = if parts.is_rare(count) {
                        FINDING_MARK
                    } else {
                        QUIET_MARK
                    };
                    writeln!(
                        formatter,
                        "  {mark}{:<28} {:>7}  {}",
                        part_name(count.kind),
                        count.rows,
                        percent(parts.share(count))
                    )?;
                }
                Ok(())
            }
            ProfileView::Spellings => {
                if !profile.spellings().has_findings() {
                    return writeln!(formatter, "  no rare spelling variants");
                }
                for group in profile.spellings().groups() {
                    let variants: Vec<String> = group
                        .variants
                        .iter()
                        .map(|variant| format!("{} ({})", variant.spelling, variant.rows))
                        .collect();
                    writeln!(
                        formatter,
                        "  {} ({}) ← {}",
                        group.usual,
                        group.rows,
                        variants.join(VALUE_SEPARATOR)
                    )?;
                }
                Ok(())
            }
            ProfileView::Lengths => {
                let lengths = profile.lengths();
                let (Some(first), Some(last)) = (lengths.bins().first(), lengths.bins().last())
                else {
                    return Ok(());
                };
                let median = lengths
                    .quartiles()
                    .map_or(0.0, |quartiles| quartiles.median);
                writeln!(
                    formatter,
                    "  {}–{} characters, median {median} · much longer than usual {}",
                    first.lengths.start(),
                    last.lengths.end(),
                    lengths.long_rows()
                )
            }
        }
    }

    fn suggestions(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let suggestions = self.suggestions;
        writeln!(formatter, "{}", style("Suggestions").bold())?;
        if let Some(kind) = self.profile.packed_part() {
            writeln!(
                formatter,
                "  most values pack several parts, among them a {}: the review splits them",
                part_name(kind)
            )?;
        } else if suggestions.is_empty() {
            return writeln!(formatter, "  none: the column looks fine");
        }
        for suggestion in suggestions.shown() {
            self.suggestion(formatter, suggestion)?;
        }
        if suggestions.hidden() > 0 {
            writeln!(formatter, "  {} more", suggestions.hidden())?;
        }
        Ok(())
    }

    fn suggestion(
        &self,
        formatter: &mut fmt::Formatter<'_>,
        suggestion: &Suggestion,
    ) -> fmt::Result {
        writeln!(
            formatter,
            "  {} {}  ({} of rows)",
            style(FINDING_MARK).yellow(),
            finding_text(&suggestion.finding, self.profile.column()),
            percent(suggestion.strength)
        )?;
        writeln!(
            formatter,
            "      e.g. {}",
            suggestion.examples.join(VALUE_SEPARATOR)
        )?;
        let action = action_text(suggestion, self.profile.column());
        writeln!(
            formatter,
            "      rule: {} · see {} · possible: {action}",
            suggestion.rule.name(),
            view_name(suggestion.rule.view()),
        )
    }
}

fn view_name(view: ProfileView) -> &'static str {
    match view {
        ProfileView::Shapes => "Shapes",
        ProfileView::Distribution => "Distribution",
        ProfileView::Positions => "Position in file",
        ProfileView::FrequentValues => "Frequent values",
        ProfileView::Characters => "Characters",
        ProfileView::Parts => "Parts",
        ProfileView::Spellings => "Spellings",
        ProfileView::Lengths => "Length",
    }
}

fn part_name(kind: PartKind) -> String {
    match kind {
        PartKind::Word => "word".to_string(),
        PartKind::Number { digits: 1 } => "number, 1 digit".to_string(),
        PartKind::Number { digits } => format!("number, {digits} digits"),
        PartKind::SeparatedNumber => "number with separators".to_string(),
        PartKind::NumberWithSuffix => "number with suffix".to_string(),
        PartKind::Code => "code".to_string(),
        PartKind::Symbols => "symbols".to_string(),
        PartKind::Bracketed => "text in brackets".to_string(),
    }
}

fn issue_name(issue: CharacterIssue) -> String {
    match issue {
        CharacterIssue::LeadingSpace => "leading space".to_string(),
        CharacterIssue::TrailingSpace => "trailing space".to_string(),
        CharacterIssue::DoubleSpace => "double space".to_string(),
        CharacterIssue::NoBreakSpace => "no-break space".to_string(),
        CharacterIssue::ControlCharacter => "control character".to_string(),
        CharacterIssue::EncodingDamage => "encoding damage".to_string(),
        CharacterIssue::Delimiter(delimiter) => format!("delimiter '{delimiter}' inside"),
    }
}

fn finding_text(finding: &Finding, column: &str) -> String {
    match finding {
        Finding::RareShapes { shapes, cluster } => {
            let shapes: Vec<String> = shapes.iter().map(|shape| shape.compact_display()).collect();
            let place = cluster.as_ref().map_or(String::new(), |rows| {
                format!(", most in rows {}–{}", rows.start + 1, rows.end)
            });
            format!("rare shapes {}{place}", shapes.join(VALUE_SEPARATOR))
        }
        Finding::ZeroAmounts { .. } => "amounts equal to zero".to_string(),
        Finding::SameAsOtherColumn { other, kind, .. } => {
            format!(
                "a {} equals column '{other}' of the same row",
                part_name(*kind)
            )
        }
        Finding::SpellingVariants { aliases } => {
            let pairs: Vec<String> = aliases
                .iter()
                .map(|(written, usual)| format!("{written} → {usual}"))
                .collect();
            format!("spelling variants {}", pairs.join(VALUE_SEPARATOR))
        }
        Finding::ExtraWhitespace => "extra spaces".to_string(),
        Finding::BracketedTail => format!("bracketed text at the end of values in '{column}'"),
        Finding::Placeholders { values } => {
            format!(
                "placeholders for no value: {}",
                values.join(VALUE_SEPARATOR)
            )
        }
    }
}

/// What a click on the suggestion in the window adds, and to which step.
fn action_text(suggestion: &Suggestion, column: &str) -> String {
    match suggestion.action(column, &ColumnSuffixes::default()) {
        SuggestedAction::Prepare(rules) => {
            let ops: Vec<String> = rules.iter().map(|rule| rule.op.to_string()).collect();
            format!("prepare in step 1: {}", ops.join(VALUE_SEPARATOR))
        }
        SuggestedAction::AddStep(step) if step.column.is_empty() => {
            "leave out of the leftover text in step 3".to_string()
        }
        SuggestedAction::AddStep(step) => format!("own column '{}' in step 3", step.column),
    }
}
