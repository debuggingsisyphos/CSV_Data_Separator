use crate::language::texts;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Button, Grid, Key, Response, RichText, ScrollArea, Stroke, TextFormat, TextStyle, Ui,
};
use splitter_core::{FieldStatus, PatternStats, Preview, PreviewRow, Span, ValueCount};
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
            Self::cell(ui, value, RichText::into);
        }
        if self.proposed_column.is_some() {
            let proposed = row.proposed.as_deref().unwrap_or_default();
            Self::cell(ui, proposed, RichText::strong);
        }
        Self::cell(ui, &row.residual, RichText::weak);
        ui.end_row();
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
