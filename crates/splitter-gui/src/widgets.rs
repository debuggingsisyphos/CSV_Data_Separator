use crate::messages;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align2, Area, Button, Context, Frame, Grid, Id, Key, Order, Response, RichText, ScrollArea,
    Stroke, TextEdit, TextFormat, TextStyle, Ui, Vec2,
};
use splitter_core::{FieldStatus, PatternStats, Preview, PreviewRow, Span, ValueCount};
use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::time::Duration;

const PERCENT: f64 = 100.0;
const ELLIPSIS: char = '…';
const UNDERLINE_WIDTH: f32 = 1.0;
pub const VALUE_SEPARATOR: &str = " · ";

pub fn percent(share: f64) -> String {
    format!("{:.1} %", share * PERCENT)
}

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
        format!("{} {}", messages::COVERAGE, percent(stats.coverage)),
        format!("{} {}", messages::UNIQUE, percent(stats.uniqueness)),
        format!("{} {}", stats.distinct_values, messages::DISTINCT),
        format!(
            "{} {}",
            stats.ambiguous_rows,
            FieldStatus::Ambiguous.label()
        ),
    ];
    if stats.out_of_range_rows > 0 {
        parts.push(format!(
            "{} {}",
            stats.out_of_range_rows,
            FieldStatus::OutOfRange.label()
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

#[derive(Clone, Copy)]
pub enum FileChoice {
    OpenCsv,
    SaveCsv,
    OpenRecipe,
    SaveRecipe,
}

impl FileChoice {
    const CSV_EXTENSIONS: [&'static str; 3] = ["csv", "tsv", "txt"];
    const RECIPE_EXTENSIONS: [&'static str; 1] = ["toml"];
    const FIELD_WIDTH: f32 = 520.0;

    pub fn field(self, ui: &mut Ui, path: &mut String) -> bool {
        ui.horizontal(|ui| {
            let edit = ui.add(TextEdit::singleline(path).desired_width(Self::FIELD_WIDTH));
            let browsed = ui.button(messages::BROWSE).clicked() && self.ask(path);
            entered(&edit, ui) || browsed
        })
        .inner
    }

    fn ask(self, path: &mut String) -> bool {
        self.pick(Path::new(path.as_str())).is_some_and(|chosen| {
            *path = chosen.display().to_string();
            true
        })
    }

    pub fn pick(self, current: &Path) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new();
        let directory = if current.is_dir() {
            Some(current)
        } else {
            current.parent().filter(|directory| directory.is_dir())
        };
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        if let Some(name) = current.file_name().filter(|_| !current.is_dir()) {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        match self {
            Self::OpenCsv => dialog
                .add_filter(messages::CSV_FILES, &Self::CSV_EXTENSIONS)
                .pick_file(),
            Self::SaveCsv => dialog
                .add_filter(messages::CSV_FILES, &Self::CSV_EXTENSIONS)
                .save_file(),
            Self::OpenRecipe => dialog
                .add_filter(messages::RECIPE_FILES, &Self::RECIPE_EXTENSIONS)
                .pick_file(),
            Self::SaveRecipe => dialog
                .add_filter(messages::RECIPE_FILES, &Self::RECIPE_EXTENSIONS)
                .save_file(),
        }
    }

    pub fn pick_folder(start: &Path) -> Option<PathBuf> {
        rfd::FileDialog::new().set_directory(start).pick_folder()
    }
}

enum Notice {
    Info(String),
    Error(String),
}

#[derive(Default)]
pub struct StatusLine {
    notice: Option<Notice>,
}

impl StatusLine {
    pub fn info(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice::Info(text.into()));
    }

    pub fn error(&mut self, error: impl Into<anyhow::Error>) {
        self.notice = Some(Notice::Error(format!("{:#}", error.into())));
    }

    pub fn clear(&mut self) {
        self.notice = None;
    }

    pub fn report<T, E: Into<anyhow::Error>>(&mut self, result: Result<T, E>) -> Option<T> {
        result.map_err(|error| self.error(error)).ok()
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let Some(notice) = &self.notice else {
            return;
        };
        let text = match notice {
            Notice::Info(text) => RichText::new(text).strong(),
            Notice::Error(text) => RichText::new(text).color(ui.visuals().error_fg_color),
        };
        let dismissed = ui
            .horizontal_wrapped(|ui| {
                let dismissed = ui.small_button(messages::DISMISS).clicked();
                ui.label(text);
                dismissed
            })
            .inner;
        if dismissed {
            self.clear();
        }
    }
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
        ui.strong(messages::ORIGINAL)
            .on_hover_text(messages::ORIGINAL_HINT);
        for column in &self.preview.columns {
            ui.strong(column);
        }
        if let Some(column) = self.proposed_column {
            let marked = ui.visuals().selection.bg_fill;
            ui.label(RichText::new(column).strong().background_color(marked))
                .on_hover_text(messages::PROPOSED_COLUMN_HINT);
        }
        ui.strong(&self.preview.residual_column)
            .on_hover_text(messages::RESIDUAL_COLUMN_HINT);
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

pub struct InlineError<E>(pub Option<E>);

impl<E: Display> InlineError<E> {
    pub fn show(&self, ui: &mut Ui) {
        if let Some(error) = &self.0 {
            let color = ui.visuals().error_fg_color;
            ui.label(RichText::new(error.to_string()).small().color(color));
        }
    }
}

pub struct Toast {
    text: String,
    undoable: bool,
    shown_at: Option<f64>,
    expired: bool,
}

impl Toast {
    const SECONDS: f64 = 6.0;
    const BOTTOM_MARGIN: f32 = 24.0;

    pub fn new(text: String, undoable: bool) -> Self {
        Self {
            text,
            undoable,
            shown_at: None,
            expired: false,
        }
    }

    pub fn is_expired(&self) -> bool {
        self.expired
    }

    pub fn show(&mut self, context: &Context) -> bool {
        let now = context.input(|input| input.time);
        let shown_at = *self.shown_at.get_or_insert(now);
        let remaining = Self::SECONDS - (now - shown_at);
        if remaining <= 0.0 {
            self.expired = true;
            return false;
        }
        context.request_repaint_after(Duration::from_secs_f64(remaining));
        let undo = Area::new(Id::unique("toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -Self::BOTTOM_MARGIN))
            .order(Order::Foreground)
            .show(context, |ui| {
                Frame::popup(ui.style())
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(&self.text);
                            self.undoable && ui.button(messages::UNDO).clicked()
                        })
                        .inner
                    })
                    .inner
            })
            .inner;
        self.expired |= undo;
        undo
    }
}
