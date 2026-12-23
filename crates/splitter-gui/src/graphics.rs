use crate::language::texts;
use eframe::egui::{
    Align2, Button, Color32, FontId, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    TextStyle, Ui, Vec2, Widget,
};
use std::f32::consts::TAU;

struct Palette {
    filled: Color32,
    faded: Color32,
    track: Color32,
    on_filled: Color32,
    weak: Color32,
    text: Color32,
    unusual: Color32,
    hovered: Color32,
    declined: Color32,
}

impl Palette {
    const FADED_OPACITY: f32 = 0.4;

    fn of(ui: &Ui) -> Self {
        let visuals = ui.visuals();
        let filled = visuals.selection.bg_fill;
        Self {
            filled,
            faded: filled.gamma_multiply(Self::FADED_OPACITY),
            track: visuals.widgets.inactive.bg_fill,
            on_filled: visuals.selection.stroke.color,
            weak: visuals.weak_text_color(),
            text: visuals.text_color(),
            unusual: visuals.warn_fg_color,
            hovered: visuals.widgets.hovered.weak_bg_fill,
            declined: visuals.error_fg_color,
        }
    }
}

fn clamped(share: f64) -> f32 {
    share.clamp(0.0, 1.0) as f32
}

pub struct ShareRing {
    share: f64,
}

impl ShareRing {
    const DIAMETER: f32 = 18.0;
    const THICKNESS: f32 = 4.0;
    const SEGMENTS_PER_TURN: f32 = 64.0;
    const TWELVE_O_CLOCK: f32 = -TAU / 4.0;

    pub fn new(share: f64) -> Self {
        Self { share }
    }

    pub fn labelled(ui: &mut Ui, share: f64, caption: &str) -> Response {
        ui.horizontal(|ui| {
            ui.add(Self::new(share));
            ui.label(format!("{} {caption}", texts().percent(share)));
        })
        .response
    }

    fn arc(center: Pos2, radius: f32, share: f32) -> Vec<Pos2> {
        let segments = (share * Self::SEGMENTS_PER_TURN).ceil().max(1.0) as usize;
        (0..=segments)
            .map(|segment| {
                let turned = share * segment as f32 / segments as f32;
                center + radius * Vec2::angled(Self::TWELVE_O_CLOCK + TAU * turned)
            })
            .collect()
    }
}

impl Widget for ShareRing {
    fn ui(self, ui: &mut Ui) -> Response {
        let size = Vec2::splat(Self::DIAMETER);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let palette = Palette::of(ui);
        let painter = ui.painter();
        let radius = (Self::DIAMETER - Self::THICKNESS) / 2.0;
        painter.circle_stroke(
            rect.center(),
            radius,
            Stroke::new(Self::THICKNESS, palette.track),
        );
        let share = clamped(self.share);
        if share > 0.0 {
            let arc = Self::arc(rect.center(), radius, share);
            painter.add(Shape::line(
                arc,
                Stroke::new(Self::THICKNESS, palette.filled),
            ));
        }
        response.on_hover_text(texts().percent(self.share))
    }
}

pub struct ShareBar {
    share: f64,
    preview: Option<f64>,
}

impl ShareBar {
    const HEIGHT: f32 = 10.0;
    const WIDTH: f32 = 140.0;
    const CORNER_RADIUS: u8 = 2;

    pub fn new(share: f64) -> Self {
        Self {
            share,
            preview: None,
        }
    }

    pub fn with_preview(mut self, preview: f64) -> Self {
        self.preview = Some(preview);
        self
    }

    fn part(rect: Rect, share: f64) -> Rect {
        Rect::from_min_size(
            rect.min,
            Vec2::new(rect.width() * clamped(share), rect.height()),
        )
    }
}

impl Widget for ShareBar {
    fn ui(self, ui: &mut Ui) -> Response {
        let size = Vec2::new(Self::WIDTH, Self::HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let palette = Palette::of(ui);
        let painter = ui.painter();
        painter.rect_filled(rect, Self::CORNER_RADIUS, palette.track);
        if let Some(preview) = self.preview {
            painter.rect_filled(
                Self::part(rect, preview),
                Self::CORNER_RADIUS,
                palette.faded,
            );
        }
        painter.rect_filled(
            Self::part(rect, self.share),
            Self::CORNER_RADIUS,
            palette.filled,
        );
        response
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Open,
    Current,
    Done,
    Noise,
    Declined,
    Undo,
}

impl Mark {
    const SIZE: f32 = 14.0;
    const BUTTON_SIZE: Vec2 = Vec2::new(24.0, 20.0);
    const STROKE: f32 = 2.0;
    const CHECK: [Vec2; 3] = [
        Vec2::new(-1.0, 0.0),
        Vec2::new(-0.3, 0.7),
        Vec2::new(1.0, -0.7),
    ];
    const CROSS: [[Vec2; 2]; 2] = [
        [Vec2::new(-0.7, -0.7), Vec2::new(0.7, 0.7)],
        [Vec2::new(-0.7, 0.7), Vec2::new(0.7, -0.7)],
    ];
    const ARROW_HEAD: [Vec2; 3] = [
        Vec2::new(-0.4, -1.0),
        Vec2::new(-1.0, -0.4),
        Vec2::new(-0.4, 0.2),
    ];
    const ARROW_SHAFT: [Vec2; 6] = [
        Vec2::new(-1.0, -0.4),
        Vec2::new(0.4, -0.4),
        Vec2::new(1.0, 0.0),
        Vec2::new(1.0, 0.5),
        Vec2::new(0.4, 0.9),
        Vec2::new(-0.4, 0.9),
    ];
    const DASH: [Vec2; 2] = [Vec2::new(-0.8, 0.0), Vec2::new(0.8, 0.0)];

    fn scaled(center: Pos2, radius: f32, points: &[Vec2]) -> Vec<Pos2> {
        points
            .iter()
            .map(|point| center + *point * radius)
            .collect()
    }

    /// A small button showing the mark, grey until the mouse is on it: it offers something that
    /// is not done yet.
    pub fn button(self, ui: &mut Ui, enabled: bool) -> Response {
        let button = Button::new("").min_size(Self::BUTTON_SIZE);
        let response = ui.add_enabled(enabled, button);
        let palette = Palette::of(ui);
        let color = if response.hovered() {
            palette.filled
        } else {
            palette.weak
        };
        self.paint(ui, response.rect.center(), color);
        response
    }

    fn color(self, palette: &Palette) -> Color32 {
        match self {
            Self::Current | Self::Done => palette.filled,
            Self::Open | Self::Noise | Self::Undo => palette.weak,
            Self::Declined => palette.declined,
        }
    }

    fn paint(self, ui: &Ui, center: Pos2, color: Color32) {
        let painter = ui.painter();
        let radius = Self::SIZE / 2.0 - Self::STROKE;
        let stroke = Stroke::new(Self::STROKE, color);
        let line = |points: &[Vec2]| {
            painter.add(Shape::line(Self::scaled(center, radius, points), stroke));
        };
        match self {
            Self::Open => {
                painter.circle_stroke(center, radius, stroke);
            }
            Self::Current => {
                painter.circle_filled(center, radius, color);
            }
            Self::Done => line(&Self::CHECK),
            Self::Noise => line(&Self::DASH),
            Self::Declined => Self::CROSS.iter().for_each(|stroke| line(stroke)),
            Self::Undo => {
                line(&Self::ARROW_HEAD);
                line(&Self::ARROW_SHAFT);
            }
        }
    }
}

impl Widget for Mark {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(Self::SIZE), Sense::hover());
        self.paint(ui, rect.center(), self.color(&Palette::of(ui)));
        response
    }
}

pub struct StepBadge(pub usize);

impl StepBadge {
    const DIAMETER: f32 = 24.0;
    const FONT_SIZE: f32 = 14.0;
}

impl Widget for StepBadge {
    fn ui(self, ui: &mut Ui) -> Response {
        let size = Vec2::splat(Self::DIAMETER);
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        let palette = Palette::of(ui);
        let painter = ui.painter();
        painter.circle_filled(rect.center(), Self::DIAMETER / 2.0, palette.filled);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            self.0.to_string(),
            FontId::proportional(Self::FONT_SIZE),
            palette.on_filled,
        );
        response
    }
}

/// A bar of a chart: how many rows, whether they stand out, and whether they are shown now.
pub struct Bar {
    pub label: String,
    pub rows: usize,
    pub share: f64,
    pub unusual: bool,
    pub active: bool,
}

impl Bar {
    fn colors(&self, palette: &Palette) -> (Color32, Color32) {
        if self.unusual {
            (palette.unusual, palette.unusual)
        } else {
            (palette.filled, palette.text)
        }
    }

    fn highlight(&self, palette: &Palette, hovered: bool) -> Option<Color32> {
        if self.active {
            Some(palette.faded)
        } else {
            hovered.then_some(palette.hovered)
        }
    }
}

/// Bars one below the other with their labels and counts; a click picks a bar.
pub struct BarList<'a> {
    pub bars: &'a [Bar],
    pub monospace: bool,
    pub hint: &'a str,
    pub count: &'a dyn Fn(usize) -> String,
}

impl BarList<'_> {
    const ROW_HEIGHT: f32 = 22.0;
    const TRACK_HEIGHT: f32 = 8.0;
    const COUNT_WIDTH: f32 = 64.0;
    const PADDING: f32 = 6.0;
    const MAX_LABEL_SHARE: f32 = 0.45;
    const MIN_BAR_WIDTH: f32 = 2.0;
    const CORNER_RADIUS: u8 = 2;

    pub fn show(&self, ui: &mut Ui) -> Option<usize> {
        let width = ui.available_width();
        let style = if self.monospace {
            TextStyle::Monospace
        } else {
            TextStyle::Body
        };
        let font = style.resolve(ui.style());
        let widest = self
            .bars
            .iter()
            .map(|bar| {
                ui.painter()
                    .layout_no_wrap(bar.label.clone(), font.clone(), Color32::WHITE)
                    .size()
                    .x
            })
            .fold(0.0, f32::max);
        let label_width = (widest + 2.0 * Self::PADDING).min(width * Self::MAX_LABEL_SHARE);
        let mut clicked = None;
        for (index, bar) in self.bars.iter().enumerate() {
            let size = Vec2::new(width, Self::ROW_HEIGHT);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            let palette = Palette::of(ui);
            let painter = ui.painter();
            if let Some(fill) = bar.highlight(&palette, response.hovered()) {
                painter.rect_filled(rect, Self::CORNER_RADIUS, fill);
            }
            let (fill, text) = bar.colors(&palette);
            let label_area = Rect::from_min_size(rect.min, Vec2::new(label_width, rect.height()));
            painter.with_clip_rect(label_area).text(
                rect.left_center() + Vec2::new(Self::PADDING, 0.0),
                Align2::LEFT_CENTER,
                &bar.label,
                font.clone(),
                text,
            );
            let track = Rect::from_min_max(
                Pos2::new(
                    rect.left() + label_width,
                    rect.center().y - Self::TRACK_HEIGHT / 2.0,
                ),
                Pos2::new(
                    rect.right() - Self::COUNT_WIDTH,
                    rect.center().y + Self::TRACK_HEIGHT / 2.0,
                ),
            );
            painter.rect_filled(track, Self::CORNER_RADIUS, palette.track);
            let filled_width = (track.width() * clamped(bar.share)).max(Self::MIN_BAR_WIDTH);
            let filled = Rect::from_min_size(track.min, Vec2::new(filled_width, track.height()));
            painter.rect_filled(filled, Self::CORNER_RADIUS, fill);
            painter.text(
                rect.right_center() - Vec2::new(Self::PADDING, 0.0),
                Align2::RIGHT_CENTER,
                (self.count)(bar.rows),
                TextStyle::Body.resolve(ui.style()),
                text,
            );
            if response.on_hover_text(self.hint).clicked() {
                clicked = Some(index);
            }
        }
        clicked
    }
}

/// Bars side by side over an axis, such as amounts or lengths; a click picks a bar.
pub struct ColumnChart<'a> {
    pub bars: &'a [Bar],
}

impl ColumnChart<'_> {
    const HEIGHT: f32 = 150.0;
    const GAP: f32 = 3.0;
    const MIN_HEIGHT: f32 = 2.0;
    const CORNER_RADIUS: u8 = 1;

    pub fn show(&self, ui: &mut Ui) -> Option<usize> {
        let size = Vec2::new(ui.available_width(), Self::HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let count = self.bars.len().max(1) as f32;
        let width = (rect.width() - Self::GAP * (count - 1.0)) / count;
        let top = self
            .bars
            .iter()
            .map(|bar| bar.rows as f32)
            .fold(f32::MIN_POSITIVE, f32::max);
        let mut clicked = None;
        for (index, bar) in self.bars.iter().enumerate() {
            let left = rect.left() + index as f32 * (width + Self::GAP);
            let column = Rect::from_min_max(
                Pos2::new(left, rect.top()),
                Pos2::new(left + width, rect.bottom()),
            );
            let response =
                ui.interact(column, ui.scope_id().with(("chart", index)), Sense::click());
            let palette = Palette::of(ui);
            if let Some(fill) = bar.highlight(&palette, response.hovered()) {
                ui.painter().rect_filled(column, Self::CORNER_RADIUS, fill);
            }
            if bar.rows > 0 {
                let height = (rect.height() * bar.rows as f32 / top).max(Self::MIN_HEIGHT);
                let filled = Rect::from_min_max(
                    Pos2::new(left, rect.bottom() - height),
                    Pos2::new(left + width, rect.bottom()),
                );
                let (fill, _) = bar.colors(&palette);
                ui.painter().rect_filled(filled, Self::CORNER_RADIUS, fill);
            }
            if response.on_hover_text(&bar.label).clicked() {
                clicked = Some(index);
            }
        }
        clicked
    }
}

/// The rows of a file as a strip of blocks, the blocks with marked rows standing out.
pub struct PositionChart<'a> {
    pub blocks: &'a [Bar],
}

impl PositionChart<'_> {
    const HEIGHT: f32 = 40.0;
    const GAP: f32 = 2.0;
    const CORNER_RADIUS: u8 = 1;
    const OUTLINE: f32 = 1.0;

    pub fn show(&self, ui: &mut Ui) -> Option<usize> {
        let size = Vec2::new(ui.available_width(), Self::HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let count = self.blocks.len().max(1) as f32;
        let width = (rect.width() - Self::GAP * (count - 1.0)) / count;
        let mut clicked = None;
        for (index, block) in self.blocks.iter().enumerate() {
            let left = rect.left() + index as f32 * (width + Self::GAP);
            let tick =
                Rect::from_min_size(Pos2::new(left, rect.top()), Vec2::new(width, rect.height()));
            let response = ui.interact(tick, ui.scope_id().with(("block", index)), Sense::click());
            let palette = Palette::of(ui);
            let fill = if block.rows > 0 {
                palette.unusual
            } else {
                palette.faded
            };
            ui.painter().rect_filled(tick, Self::CORNER_RADIUS, fill);
            if response.hovered() || block.active {
                let outline = Stroke::new(Self::OUTLINE, palette.text);
                ui.painter()
                    .rect_stroke(tick, Self::CORNER_RADIUS, outline, StrokeKind::Outside);
            }
            if response.on_hover_text(&block.label).clicked() {
                clicked = Some(index);
            }
        }
        clicked
    }
}

/// A view of a column as a dot: orange when it has findings, ticked once it was looked at,
/// ringed while shown.
pub struct ViewDot {
    pub has_findings: bool,
    pub seen: bool,
    pub current: bool,
}

impl ViewDot {
    const SIZE: Vec2 = Vec2::new(20.0, 30.0);
    const DOT_OFFSET: Vec2 = Vec2::new(0.0, 6.0);
    const TICK_OFFSET: Vec2 = Vec2::new(0.0, -8.0);
    const DOT_RADIUS: f32 = 5.0;
    const RING_RADIUS: f32 = 8.0;
    const RING_WIDTH: f32 = 2.0;
    const TICK_SCALE: f32 = 4.0;
}

impl Widget for ViewDot {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, response) = ui.allocate_exact_size(Self::SIZE, Sense::click());
        let palette = Palette::of(ui);
        let painter = ui.painter();
        let center = rect.center() + Self::DOT_OFFSET;
        if self.current {
            painter.circle_stroke(
                center,
                Self::RING_RADIUS,
                Stroke::new(Self::RING_WIDTH, palette.text),
            );
        }
        let color = if self.has_findings {
            palette.unusual
        } else {
            palette.weak
        };
        painter.circle_filled(center, Self::DOT_RADIUS, color);
        if self.seen {
            let tick = Mark::scaled(
                rect.center() + Self::TICK_OFFSET,
                Self::TICK_SCALE,
                &Mark::CHECK,
            );
            painter.add(Shape::line(tick, Stroke::new(Mark::STROKE, palette.filled)));
        }
        response
    }
}
