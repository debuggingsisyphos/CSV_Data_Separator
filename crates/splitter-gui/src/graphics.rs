use crate::language::texts;
use eframe::egui::{
    Align2, Color32, FontId, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, Widget,
};
use std::f32::consts::TAU;

struct Palette {
    filled: Color32,
    faded: Color32,
    track: Color32,
    on_filled: Color32,
    weak: Color32,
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
}

impl Mark {
    const SIZE: f32 = 14.0;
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
    const DASH: [Vec2; 2] = [Vec2::new(-0.8, 0.0), Vec2::new(0.8, 0.0)];

    fn scaled(center: Pos2, radius: f32, points: &[Vec2]) -> Vec<Pos2> {
        points
            .iter()
            .map(|point| center + *point * radius)
            .collect()
    }
}

impl Widget for Mark {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(Self::SIZE), Sense::hover());
        let palette = Palette::of(ui);
        let painter = ui.painter();
        let center = rect.center();
        let radius = Self::SIZE / 2.0 - Self::STROKE;
        let line = |points: &[Vec2], color: Color32| {
            let points = Self::scaled(center, radius, points);
            painter.add(Shape::line(points, Stroke::new(Self::STROKE, color)));
        };
        match self {
            Self::Open => {
                painter.circle_stroke(center, radius, Stroke::new(Self::STROKE, palette.weak));
            }
            Self::Current => {
                painter.circle_filled(center, radius, palette.filled);
            }
            Self::Done => line(&Self::CHECK, palette.filled),
            Self::Noise => line(&Self::DASH, palette.weak),
            Self::Declined => {
                for stroke in Self::CROSS {
                    line(&stroke, palette.declined);
                }
            }
        }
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
