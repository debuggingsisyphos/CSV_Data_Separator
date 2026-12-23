use crate::language::texts;
use crate::regex_outline::{RegexOutline, RegexPart, RegexPartKind};
use crate::widgets::shortened;
use eframe::egui::text::LayoutJob;
use eframe::egui::text_edit::{TextEditOutput, TextEditState};
use eframe::egui::{
    Color32, Galley, Id, Response, RichText, Stroke, TextBuffer, TextEdit, TextFormat, TextStyle,
    Ui, Vec2, Visuals,
};

/// A text field for a regex: it colours the components, underlines the pair of brackets at the
/// cursor, marks brackets without a partner and explains the component under the pointer.
pub struct RegexField<'a> {
    pattern: &'a mut String,
    id_salt: &'static str,
    hint: &'static str,
    width: Option<f32>,
    wraps: bool,
    value_group: Option<usize>,
}

impl<'a> RegexField<'a> {
    const EXPLAINED_CHARACTERS_SHOWN: usize = 60;

    pub fn new(pattern: &'a mut String, id_salt: &'static str) -> Self {
        Self {
            pattern,
            id_salt,
            hint: "",
            width: None,
            wraps: false,
            value_group: None,
        }
    }

    pub fn hint(self, hint: &'static str) -> Self {
        Self { hint, ..self }
    }

    pub fn width(self, width: f32) -> Self {
        Self {
            width: Some(width),
            ..self
        }
    }

    /// Fills the width and wraps a long regex into further lines.
    pub fn wrapping(self) -> Self {
        Self {
            wraps: true,
            ..self.width(f32::INFINITY)
        }
    }

    /// The group whose text becomes the column's value.
    pub fn value_group(self, value_group: Option<usize>) -> Self {
        Self {
            value_group,
            ..self
        }
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let id = ui.make_persistent_id(self.id_salt);
        let cursor = Self::cursor(ui, id);
        let wraps = self.wraps;
        let mut layouter = |ui: &Ui, text: &dyn TextBuffer, wrap_width: f32| {
            let mut job = Self::coloured(ui, text.as_str(), cursor);
            job.break_on_newline = wraps;
            job.wrap.max_width = wrap_width;
            ui.fonts_mut(|fonts| fonts.layout_job(job))
        };
        let mut field = if wraps {
            TextEdit::multiline(self.pattern).desired_rows(1)
        } else {
            TextEdit::singleline(self.pattern)
        };
        if let Some(width) = self.width {
            field = field.desired_width(width);
        }
        let output = field
            .id(id)
            .font(TextStyle::Monospace)
            .hint_text(self.hint)
            .layouter(&mut layouter)
            .show(ui);
        Self::explained(output, self.pattern, self.value_group)
    }

    /// The character the cursor is before, while the field is being edited.
    fn cursor(ui: &Ui, id: Id) -> Option<usize> {
        if !ui.memory(|memory| memory.has_focus(id)) {
            return None;
        }
        let selection = TextEditState::load(ui.ctx(), id)?.cursor.char_range()?;
        Some(selection.primary.index.0)
    }

    fn coloured(ui: &Ui, pattern: &str, cursor: Option<usize>) -> LayoutJob {
        let outline = RegexOutline::of(pattern);
        let pair = cursor.and_then(|cursor| outline.pair_beside(byte_position(pattern, cursor)));
        let colors = RegexColors::of(ui.visuals());
        let font_id = TextStyle::Monospace.resolve(ui.style());
        let mut job = LayoutJob::default();
        for part in outline.parts() {
            let is_in_pair = pair.is_some_and(|pair| pair.contains(&part));
            let format = TextFormat {
                font_id: font_id.clone(),
                ..colors.format(ui.visuals(), part, is_in_pair)
            };
            job.append(&pattern[part.span.clone()], 0.0, format);
        }
        job
    }

    fn explained(output: TextEditOutput, pattern: &str, value_group: Option<usize>) -> Response {
        let response = output.response.response;
        let outline = RegexOutline::of(pattern);
        let hovered = response
            .hover_pos()
            .and_then(|pointer| character_at(&output.galley, pointer - output.galley_pos))
            .and_then(|character| outline.part_at(byte_position(pattern, character)));
        let Some(part) = hovered else {
            return response;
        };
        response.on_hover_ui_at_pointer(|ui| {
            let explained = &pattern[outline.extent_of(part)];
            let explained = shortened(explained, Self::EXPLAINED_CHARACTERS_SHOWN);
            ui.label(RichText::new(explained).monospace().strong());
            ui.label(texts().regex.explanation(part, value_group));
        })
    }
}

fn byte_position(text: &str, character: usize) -> usize {
    text.char_indices()
        .nth(character)
        .map_or(text.len(), |(position, _)| position)
}

/// The index of the character drawn at the position, if there is one.
fn character_at(galley: &Galley, position: Vec2) -> Option<usize> {
    if !galley.rect.contains(position.to_pos2()) {
        return None;
    }
    let nearest_gap = galley.cursor_from_pos(position);
    let is_left_of_gap = position.x < galley.pos_from_cursor(nearest_gap).left();
    let character = if is_left_of_gap {
        nearest_gap.index.0.checked_sub(1)?
    } else {
        nearest_gap.index.0
    };
    (character < galley.text().chars().count()).then_some(character)
}

/// The colours of the components, readable on the background of a text field.
struct RegexColors {
    characters: Color32,
    position: Color32,
    repetition: Color32,
    brackets_by_depth: [Color32; 3],
}

impl RegexColors {
    const UNDERLINE_WIDTH: f32 = 2.0;
    const DARK: Self = Self {
        characters: Color32::from_rgb(110, 190, 255),
        position: Color32::from_rgb(200, 165, 255),
        repetition: Color32::from_rgb(255, 165, 115),
        brackets_by_depth: [
            Color32::from_rgb(255, 215, 0),
            Color32::from_rgb(90, 220, 130),
            Color32::from_rgb(245, 140, 225),
        ],
    };
    const LIGHT: Self = Self {
        characters: Color32::from_rgb(0, 95, 170),
        position: Color32::from_rgb(115, 50, 170),
        repetition: Color32::from_rgb(165, 70, 0),
        brackets_by_depth: [
            Color32::from_rgb(125, 95, 0),
            Color32::from_rgb(0, 120, 60),
            Color32::from_rgb(185, 20, 130),
        ],
    };

    fn of(visuals: &Visuals) -> &'static Self {
        if visuals.dark_mode {
            &Self::DARK
        } else {
            &Self::LIGHT
        }
    }

    fn format(&self, visuals: &Visuals, part: &RegexPart, is_in_pair: bool) -> TextFormat {
        if part.is_wrong() {
            let error = visuals.error_fg_color;
            return TextFormat {
                color: error,
                underline: Stroke::new(Self::UNDERLINE_WIDTH, error),
                ..Default::default()
            };
        }
        let color = self.color(visuals, &part.kind);
        // A line below the bracket and no box around it, which would hide the text cursor.
        let underline = if is_in_pair {
            Stroke::new(Self::UNDERLINE_WIDTH, color)
        } else {
            Stroke::NONE
        };
        TextFormat {
            color,
            underline,
            ..Default::default()
        }
    }

    fn color(&self, visuals: &Visuals, kind: &RegexPartKind) -> Color32 {
        match kind {
            RegexPartKind::Literal | RegexPartKind::EscapedLiteral => visuals.text_color(),
            RegexPartKind::SetMembers | RegexPartKind::Characters(_) => self.characters,
            RegexPartKind::Position(_) | RegexPartKind::IgnoreCase | RegexPartKind::Options => {
                self.position
            }
            RegexPartKind::Repetition(_) | RegexPartKind::Alternative => self.repetition,
            RegexPartKind::UnknownEscape => visuals.error_fg_color,
            RegexPartKind::Bracket(bracket) => {
                self.brackets_by_depth[bracket.depth % self.brackets_by_depth.len()]
            }
        }
    }
}
