use crate::language::{Layer, texts};
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align, Align2, Button, Color32, FontId, Frame, Grid, Key, KeyboardShortcut, Label, Layout,
    Modifiers, Panel, Response, RichText, ScrollArea, Sense, Stroke, TextFormat, TextStyle,
    TextWrapMode, Ui, Vec2,
};
use splitter_core::{
    FieldOutcome, FieldStatus, PatternStats, Preview, PreviewRow, Span, ValueCount,
};
use std::path::Path;

const ELLIPSIS: char = '…';
const UNDERLINE_WIDTH: f32 = 1.0;
pub const VALUE_SEPARATOR: &str = " · ";

pub fn value_counts(values: &[ValueCount], limit: usize) -> String {
    values
        .iter()
        .take(limit)
        .map(|count| format!("{} ({})", count.value, count.rows))
        .collect::<Vec<_>>()
        .join(VALUE_SEPARATOR)
}

pub fn value_lines(values: &[ValueCount], limit: usize) -> String {
    values
        .iter()
        .take(limit)
        .map(|count| format!("{}  ({})", count.value, count.rows))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn shortened(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut short: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    short.push(ELLIPSIS);
    short
}

pub fn stats_summary(stats: &PatternStats) -> String {
    let mut parts = vec![
        format!("{} {}", texts().coverage, texts().percent(stats.coverage)),
        format!("{} {}", texts().unique, texts().percent(stats.uniqueness)),
        texts().distinct.of(stats.distinct_values),
        format!(
            "{} {}",
            stats.ambiguous_rows,
            texts().field_status(FieldStatus::Ambiguous)
        ),
    ];
    if stats.out_of_range_rows > 0 {
        parts.push(format!(
            "{} {}",
            stats.out_of_range_rows,
            texts().field_status(FieldStatus::OutOfRange)
        ));
    }
    parts.join(VALUE_SEPARATOR)
}

pub fn highlighted(ui: &Ui, cell: &str, proposal: &[Span], recipe: &[Span]) -> LayoutJob {
    let visuals = ui.visuals();
    let plain = TextFormat {
        font_id: TextStyle::Body.resolve(ui.style()),
        color: visuals.text_color(),
        ..Default::default()
    };
    let taken = TextFormat {
        background: visuals.widgets.inactive.bg_fill,
        italics: true,
        ..plain.clone()
    };
    let proposed = TextFormat {
        background: visuals.selection.bg_fill,
        color: visuals.strong_text_color(),
        underline: Stroke::new(UNDERLINE_WIDTH, visuals.strong_text_color()),
        ..plain.clone()
    };
    let overlaps_proposal = |span: &Span| {
        proposal
            .iter()
            .any(|marked| marked.start < span.end && span.start < marked.end)
    };
    let mut marks: Vec<(&Span, &TextFormat)> =
        proposal.iter().map(|span| (span, &proposed)).collect();
    marks.extend(
        recipe
            .iter()
            .filter(|span| !overlaps_proposal(span))
            .map(|span| (span, &taken)),
    );
    marks.sort_by_key(|(span, _)| span.start);
    let mut job = LayoutJob::default();
    let mut position = 0;
    for (span, format) in marks {
        if span.start < position {
            continue;
        }
        job.append(&cell[position..span.start], 0.0, plain.clone());
        job.append(&cell[span.clone()], 0.0, format.clone());
        position = span.end;
    }
    job.append(&cell[position..], 0.0, plain);
    job
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// The one filled button of a screen: the action most likely next.
pub fn primary_button(ui: &Ui, text: impl Into<String>) -> Button<'static> {
    let visuals = ui.visuals();
    Button::new(
        RichText::new(text.into())
            .strong()
            .color(visuals.selection.stroke.color),
    )
    .fill(visuals.selection.bg_fill)
}

/// The big filled button of a screen's main decision.
pub fn prominent_button(ui: &Ui, text: impl Into<String>) -> Button<'static> {
    const TEXT_SIZE: f32 = 16.0;
    const HEIGHT: f32 = 34.0;
    let visuals = ui.visuals();
    Button::new(
        RichText::new(text.into())
            .size(TEXT_SIZE)
            .strong()
            .color(visuals.selection.stroke.color),
    )
    .fill(visuals.selection.bg_fill)
    .min_size(Vec2::new(0.0, HEIGHT))
}

pub fn path_label(ui: &mut Ui, path: &Path) -> Response {
    ui.weak(file_name(path))
        .on_hover_text(path.display().to_string())
}

pub fn entered(response: &Response, ui: &Ui) -> bool {
    response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter))
}

pub struct PreviewTable<'a> {
    pub preview: &'a Preview,
    pub proposed_column: Option<&'a str>,
}

impl PreviewTable<'_> {
    const MAX_CELL_CHARS: usize = 48;

    pub fn show(&self, ui: &mut Ui) {
        ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            Grid::new("preview_table").striped(true).show(ui, |ui| {
                self.header(ui);
                for row in &self.preview.rows {
                    self.row(ui, row);
                }
            });
        });
    }

    fn header(&self, ui: &mut Ui) {
        ui.strong(texts().original)
            .on_hover_text(texts().original_hint);
        for column in &self.preview.columns {
            ui.strong(column);
        }
        if let Some(column) = self.proposed_column {
            let marked = ui.visuals().selection.bg_fill;
            ui.label(RichText::new(column).strong().background_color(marked))
                .on_hover_text(texts().proposed_column_hint);
        }
        ui.strong(&self.preview.residual_column)
            .on_hover_text(texts().residual_column_hint);
        ui.end_row();
    }

    fn row(&self, ui: &mut Ui, row: &PreviewRow) {
        ui.label(highlighted(
            ui,
            &row.original,
            &row.proposal_spans,
            &row.recipe_spans,
        ));
        for value in &row.values {
            Self::field(ui, value, RichText::into);
        }
        if self.proposed_column.is_some() {
            match &row.proposed {
                Some(proposed) => Self::field(ui, proposed, RichText::strong),
                None => Self::cell(ui, "", RichText::strong),
            }
        }
        Self::cell(ui, &row.residual, RichText::weak);
        ui.end_row();
    }

    /// A value as `apply` writes it; where several values left it empty, the status in italics.
    fn field(ui: &mut Ui, field: &FieldOutcome, emphasis: impl FnOnce(RichText) -> RichText) {
        if field.is_ambiguous() {
            let status = texts().field_status(FieldStatus::Ambiguous);
            Self::cell(ui, status, |text| text.italics().weak());
        } else {
            Self::cell(ui, &field.value, emphasis);
        }
    }

    fn cell(ui: &mut Ui, text: &str, emphasis: impl FnOnce(RichText) -> RichText) {
        let label = ui.label(emphasis(RichText::new(shortened(
            text,
            Self::MAX_CELL_CHARS,
        ))));
        if text.chars().count() > Self::MAX_CELL_CHARS {
            label.on_hover_text(text);
        }
    }
}

/// Where the analyst is among the three layers, as a rail on the left of the screen: the layers
/// passed can be gone back to, the current one is filled.
pub struct LayerRail {
    current: Layer,
    details: [String; 3],
}

impl LayerRail {
    const WIDTH: f32 = 150.0;
    const NARROW_WIDTH: f32 = 44.0;
    const NARROW_BELOW_WINDOW_WIDTH: f32 = 1100.0;
    const BADGE_SIZE: f32 = 24.0;
    const BADGE_FONT_SIZE: f32 = 13.0;
    const CONNECTOR_LENGTH: f32 = 14.0;
    const CORNER_RADIUS: u8 = 6;
    const MARGIN: i8 = 4;
    const TOP_SPACE: f32 = 8.0;

    pub fn at(current: Layer) -> Self {
        Self {
            current,
            details: Default::default(),
        }
    }

    pub fn detail(mut self, layer: Layer, detail: impl Into<String>) -> Self {
        self.details[layer as usize] = detail.into();
        self
    }

    /// Shows the rail as a panel; returns a layer passed that was clicked.
    pub fn show(self, ui: &mut Ui) -> Option<Layer> {
        let narrow = ui.ctx().content_rect().width() < Self::NARROW_BELOW_WINDOW_WIDTH;
        let width = if narrow {
            Self::NARROW_WIDTH
        } else {
            Self::WIDTH
        };
        Panel::left("layers")
            .resizable(false)
            .exact_size(width)
            .show(ui, |ui| {
                ui.add_space(Self::TOP_SPACE);
                Layer::ALL
                    .into_iter()
                    .filter_map(|layer| self.layer(ui, layer, narrow))
                    .last()
            })
            .inner
    }

    fn layer(&self, ui: &mut Ui, layer: Layer, narrow: bool) -> Option<Layer> {
        if layer != Layer::File {
            let size = Vec2::new(Self::BADGE_SIZE, Self::CONNECTOR_LENGTH);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
            ui.painter().vline(rect.center().x, rect.y_range(), stroke);
        }
        let (title, hint) = texts().column_check.layer(layer);
        let detail = &self.details[layer as usize];
        let is_current = layer == self.current;
        let fill = if is_current {
            ui.visuals().widgets.inactive.bg_fill
        } else {
            Color32::TRANSPARENT
        };
        let response = Frame::new()
            .fill(fill)
            .corner_radius(Self::CORNER_RADIUS)
            .inner_margin(Self::MARGIN)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    self.badge(ui, layer);
                    if !narrow {
                        ui.vertical(|ui| {
                            let title = RichText::new(title).strong();
                            ui.label(if layer > self.current {
                                title.weak()
                            } else {
                                title
                            });
                            let detail = RichText::new(detail).small().weak();
                            ui.add(Label::new(detail).truncate());
                        });
                    }
                });
            })
            .response;
        let is_passed = layer < self.current;
        let sense = if is_passed {
            Sense::click()
        } else {
            Sense::hover()
        };
        let hover = format!("{} {title}: {hint}\n{detail}", layer.number());
        let clicked = response.interact(sense).on_hover_text(hover).clicked();
        (clicked && is_passed).then_some(layer)
    }

    fn badge(&self, ui: &mut Ui, layer: Layer) {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(Self::BADGE_SIZE), Sense::hover());
        let visuals = ui.visuals();
        let (fill, text) = match layer.cmp(&self.current) {
            std::cmp::Ordering::Less => (visuals.widgets.inactive.bg_fill, visuals.text_color()),
            std::cmp::Ordering::Equal => {
                (visuals.selection.bg_fill, visuals.selection.stroke.color)
            }
            std::cmp::Ordering::Greater => (Color32::TRANSPARENT, visuals.weak_text_color()),
        };
        let radius = Self::BADGE_SIZE / 2.0 - visuals.widgets.noninteractive.fg_stroke.width;
        ui.painter().circle(
            rect.center(),
            radius,
            fill,
            visuals.widgets.noninteractive.fg_stroke,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            layer.number().to_string(),
            FontId::proportional(Self::BADGE_FONT_SIZE),
            text,
        );
    }
}

/// One way of moving through the steps: a button of the step bar, with its key.
pub struct StepMove<A> {
    label: String,
    hint: String,
    key: Option<KeyboardShortcut>,
    recommended: bool,
    enabled: bool,
    action: A,
}

impl<A> StepMove<A> {
    pub fn new(label: impl Into<String>, action: A) -> Self {
        Self {
            label: label.into(),
            hint: String::new(),
            key: None,
            recommended: false,
            enabled: true,
            action,
        }
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    pub fn key(mut self, key: KeyboardShortcut) -> Self {
        self.key = Some(key);
        self
    }

    /// A recommended move is the filled button: the usual way on from here.
    pub fn recommended(mut self, recommended: bool) -> Self {
        self.recommended = recommended;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    fn button(&self, ui: &Ui) -> Button<'static> {
        let label = self.label.clone();
        let button = if self.recommended {
            prominent_button(ui, label)
        } else {
            Button::new(RichText::new(label).size(StepBar::<A>::TEXT_SIZE))
                .min_size(Vec2::new(0.0, StepBar::<A>::BUTTON_HEIGHT))
        };
        match &self.key {
            Some(key) => button.shortcut_text(ui.ctx().format_shortcut(key)),
            None => button,
        }
    }

    fn show(self, ui: &mut Ui) -> Option<A> {
        let button = self.button(ui);
        let mut response = ui.add_enabled(self.enabled, button);
        if !self.hint.is_empty() {
            response = response.on_hover_text(&self.hint);
        }
        response.clicked().then_some(self.action)
    }
}

/// The bar at the bottom of every screen, in the same place on each: back one step on the left,
/// the move that finishes this step on the right, and between them what that move will do.
pub struct StepBar<A> {
    note: String,
    back: Option<StepMove<A>>,
    secondary: Option<StepMove<A>>,
    primary: Option<StepMove<A>>,
    forward_key_used_by_page: bool,
    listening: bool,
}

impl<A> StepBar<A> {
    pub const FORWARD_KEY: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::Enter);
    pub const BACK_KEY: KeyboardShortcut = KeyboardShortcut::new(Modifiers::ALT, Key::ArrowUp);
    const TEXT_SIZE: f32 = 16.0;
    const BUTTON_HEIGHT: f32 = 34.0;
    const MARGIN: f32 = 6.0;
    const BACK_MARK: &'static str = "‹ ";
    const FORWARD_MARK: &'static str = "  ›";

    pub fn new(note: impl Into<String>) -> Self {
        Self {
            note: note.into(),
            back: None,
            secondary: None,
            primary: None,
            forward_key_used_by_page: false,
            listening: true,
        }
    }

    /// Back one step, also with Alt+↑.
    pub fn back(mut self, mut back: StepMove<A>) -> Self {
        back.label = format!("{}{}", Self::BACK_MARK, back.label);
        self.back = Some(back.key(Self::BACK_KEY));
        self
    }

    /// Another way on, beside the primary one.
    pub fn secondary(mut self, secondary: StepMove<A>) -> Self {
        self.secondary = Some(secondary);
        self
    }

    /// The move that finishes this step; Enter presses it while it is the recommended one and
    /// the page does not use Enter itself.
    pub fn primary(mut self, mut primary: StepMove<A>) -> Self {
        primary.label.push_str(Self::FORWARD_MARK);
        self.primary = Some(primary.key(Self::FORWARD_KEY));
        self
    }

    /// While the page decides something with Enter (an open proposal), Enter is the page's.
    pub fn forward_key_used_by_page(mut self, used: bool) -> Self {
        self.forward_key_used_by_page = used;
        self
    }

    /// Keys are not taken while a dialog of the page is open.
    pub fn listening(mut self, listening: bool) -> Self {
        self.listening = listening;
        self
    }

    /// Shows the bar as a panel along the bottom; returns the move chosen by click or key.
    pub fn show(mut self, ui: &mut Ui) -> Option<A> {
        if let Some(primary) = &mut self.primary
            && (self.forward_key_used_by_page || !primary.recommended)
        {
            primary.key = None;
        }
        let pressed = self.pressed_key(ui);
        let clicked = Panel::bottom("step_bar")
            .show(ui, |ui| {
                ui.add_space(Self::MARGIN);
                let clicked = ui
                    .horizontal(|ui| {
                        let back = self.back.take().and_then(|back| back.show(ui));
                        let forward = ui
                            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let primary = self.primary.take().and_then(|step| step.show(ui));
                                let secondary =
                                    self.secondary.take().and_then(|step| step.show(ui));
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                                    ui.label(&self.note).on_hover_text(&self.note);
                                });
                                primary.or(secondary)
                            })
                            .inner;
                        back.or(forward)
                    })
                    .inner;
                ui.add_space(Self::MARGIN);
                clicked
            })
            .inner;
        pressed.or(clicked)
    }

    /// The move whose key was pressed; it is taken out of the bar, as it has happened.
    fn pressed_key(&mut self, ui: &mut Ui) -> Option<A> {
        if !self.listening || ui.ctx().egui_wants_keyboard_input() {
            return None;
        }
        [&mut self.primary, &mut self.secondary, &mut self.back]
            .into_iter()
            .find(|slot| {
                slot.as_ref().is_some_and(|step| {
                    step.enabled
                        && step
                            .key
                            .is_some_and(|key| ui.input_mut(|input| input.consume_shortcut(&key)))
                })
            })
            .and_then(Option::take)
            .map(|step| step.action)
    }
}
