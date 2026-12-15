use crate::widgets::percent;
use eframe::egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, Widget};
use std::f32::consts::TAU;

struct ChartPalette {
    filled: Color32,
    previous: Color32,
    track: Color32,
}

impl ChartPalette {
    const PREVIOUS_OPACITY: f32 = 0.35;

    fn of(ui: &Ui) -> Self {
        let visuals = ui.visuals();
        let filled = visuals.selection.bg_fill;
        Self {
            filled,
            previous: filled.gamma_multiply(Self::PREVIOUS_OPACITY),
            track: visuals.widgets.inactive.bg_fill,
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
            ui.label(format!("{} {caption}", percent(share)));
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
        let palette = ChartPalette::of(ui);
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
        response.on_hover_text(percent(self.share))
    }
}

pub struct ShareBar {
    share: f64,
    previous: Option<f64>,
}

impl ShareBar {
    const HEIGHT: f32 = 10.0;
    const WIDTH: f32 = 140.0;
    const CORNER_RADIUS: u8 = 2;

    pub fn new(share: f64) -> Self {
        Self {
            share,
            previous: None,
        }
    }

    pub fn after(mut self, previous: f64) -> Self {
        self.previous = Some(previous);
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
        let palette = ChartPalette::of(ui);
        let painter = ui.painter();
        painter.rect_filled(rect, Self::CORNER_RADIUS, palette.track);
        if let Some(previous) = self.previous {
            painter.rect_filled(
                Self::part(rect, previous),
                Self::CORNER_RADIUS,
                palette.previous,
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
