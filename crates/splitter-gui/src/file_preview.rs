use crate::language::{ReadingTexts, is_unseen, texts, visible};
use crate::table_sort::{TableSort, heading};
use crate::widgets::fixed_width;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    Color32, Key, KeyboardShortcut, Label, Modifiers, Rect, RichText, ScrollArea, Sense, Shape,
    Stroke, TextStyle, Ui, Vec2,
    scroll_area::{ScrollBarVisibility, ScrollSource},
};
use splitter_core::{ChangeIndex, Preparation, ReadingPreview, RowOrder, RowRole};
use std::collections::BTreeSet;
use std::sync::Arc;

/// A field of a row of the file, both counted from 0.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileCell {
    pub row: usize,
    pub field: usize,
}

/// The cells the preparation changes, where the preview finds them: the stops for jumping from
/// change to change, the rows for the filter and the marks beside the scroll bar.
pub struct ChangedCells {
    stops: Vec<FileCell>,
    rows: Vec<usize>,
    marks: Vec<f32>,
}

impl ChangedCells {
    const MARK_STEPS: f32 = 1000.0;

    pub fn of(changes: &ChangeIndex, preview: &ReadingPreview) -> Self {
        let stops: Vec<FileCell> = changes
            .changed_cells()
            .into_iter()
            .map(|cell| FileCell {
                row: preview.row_of_data_row(cell.row),
                field: preview.field_of(cell.column),
            })
            .collect();
        let rows: Vec<usize> = stops
            .iter()
            .map(|cell| cell.row)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let all_rows = preview.rows().max(1) as f32;
        let steps: BTreeSet<u32> = rows
            .iter()
            .map(|&row| (row as f32 / all_rows * Self::MARK_STEPS) as u32)
            .collect();
        let marks = steps
            .into_iter()
            .map(|step| step as f32 / Self::MARK_STEPS)
            .collect();
        Self { stops, rows, marks }
    }

    pub fn count(&self) -> usize {
        self.stops.len()
    }

    fn stops_in(&self, order: &RowOrder) -> Vec<FileCell> {
        let places = order.places();
        let mut stops = self.stops.clone();
        stops.sort_by_key(|cell| places[cell.row]);
        stops
    }
}

/// Which rows the grid shows: all, or only some, in the order of the file or sorted.
enum ShownRows<'a> {
    All(usize),
    Only(&'a [usize]),
    Sorted(&'a [usize]),
}

impl<'a> ShownRows<'a> {
    /// The rows if they are not simply all of them.
    fn selection(&self) -> Option<&'a [usize]> {
        match self {
            Self::All(_) => None,
            Self::Only(rows) | Self::Sorted(rows) => Some(rows),
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::All(rows) => *rows,
            Self::Only(rows) | Self::Sorted(rows) => rows.len(),
        }
    }

    fn row(&self, position: usize) -> usize {
        match self {
            Self::All(_) => position,
            Self::Only(rows) | Self::Sorted(rows) => rows[position],
        }
    }

    fn position_of(&self, row: usize) -> Option<usize> {
        match self {
            Self::All(rows) => (row < *rows).then_some(row),
            Self::Only(rows) => rows.binary_search(&row).ok(),
            Self::Sorted(rows) => rows.iter().position(|&shown| shown == row),
        }
    }
}

/// Rows a finding points at, shown as a filter until it is cleared.
struct RowFilter {
    label: String,
    rows: Vec<usize>,
}

/// What the grid draws from: the file as read, where the rules change it, and the rule being
/// written in the editor.
pub struct PreviewSource<'a> {
    pub preview: &'a Arc<ReadingPreview>,
    pub changed: Option<&'a ChangedCells>,
    pub candidate: Option<&'a Preparation>,
}

/// The whole file as read, drawn only where visible: the header row marked, rows left out
/// greyed, changed cells tinted, hidden characters shown. It jumps from change to change, filters
/// rows and shows the selected cell before and after.
#[derive(Default)]
pub struct FilePreview {
    selected: Option<FileCell>,
    change: Option<usize>,
    only_changed: bool,
    filter: Option<RowFilter>,
    original: bool,
    jump_to: Option<FileCell>,
    horizontal_offset: f32,
    /// Sorted by a column of the file, by name.
    sort: TableSort<String>,
}

impl FilePreview {
    const ROW_NUMBER_WIDTH: f32 = 64.0;
    const CELL_WIDTH: f32 = 150.0;
    const CONTEXT_ROWS: usize = 3;
    const MARK_WIDTH: f32 = 6.0;
    const MARK_HEIGHT: f32 = 2.0;
    const CHANGED_TINT: f32 = 0.45;
    const CANDIDATE_TINT: f32 = 0.35;
    const HIDDEN_CHARACTER: char = '·';
    const HEADER_MARK: &'static str = "▶";
    const PREVIOUS: &'static str = "‹";
    const NEXT: &'static str = "›";
    const ARROW: &'static str = "→";
    const NEXT_KEY: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F3);
    const PREVIOUS_KEY: KeyboardShortcut = KeyboardShortcut::new(Modifiers::SHIFT, Key::F3);
    const ORIGINAL_KEY: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F4);

    /// Shows only these rows of the file, under the label of what they have.
    pub fn show_only(&mut self, label: String, rows: Vec<usize>) {
        self.only_changed = false;
        self.filter = Some(RowFilter { label, rows });
    }

    /// Forgets the place in the changes and the order of the rows, which a new reading moves.
    pub fn reset(&mut self) {
        self.change = None;
        self.selected = None;
        self.filter = None;
        self.sort.rows_changed();
    }

    pub fn title(ui: &mut Ui, preview: &ReadingPreview, busy: bool) {
        let says = &texts().reading;
        ui.horizontal(|ui| {
            ui.strong(says.file_as_read.fill(&[&texts().rows.of(preview.rows())]));
            if busy {
                ui.spinner();
            }
        });
    }

    /// Shows the controls, the grid and the detail strip; returns a row chosen as the header.
    pub fn show(&mut self, ui: &mut Ui, source: &PreviewSource) -> Option<usize> {
        let says = &texts().reading;
        self.follow_sort(ui, source.preview);
        self.keys(ui, source);
        ui.horizontal_wrapped(|ui| {
            self.view_switch(ui, says);
            ui.separator();
            self.change_controls(ui, says, source.changed);
        });
        let detail_height = ui.spacing().interact_size.y * 2.0;
        let grid_height = (ui.available_height() - detail_height).max(0.0);
        let chosen = ui
            .allocate_ui(Vec2::new(ui.available_width(), grid_height), |ui| {
                if let Some(clicked) = self.header_line(ui, source.preview) {
                    self.sort.choose_next(clicked);
                    self.change = None;
                }
                self.grid(ui, source)
            })
            .inner;
        ui.separator();
        self.detail_strip(ui, says, source);
        chosen
    }

    /// Sorts by the values as prepared, also while the original is shown, so that switching
    /// between the two leaves every row in its place.
    fn follow_sort(&mut self, ui: &Ui, preview: &Arc<ReadingPreview>) {
        let position = self
            .sort
            .chosen()
            .and_then(|sorted| Self::column_named(preview, &sorted.column));
        let Some(position) = position else {
            self.sort.clear();
            return;
        };
        self.sort.follow(ui, |sorted| {
            let preview = Arc::clone(preview);
            move |wanted| {
                preview
                    .sorted_by(position, sorted.direction, || wanted.still())
                    .ok()
                    .flatten()
            }
        });
    }

    fn column_named(preview: &ReadingPreview, name: &str) -> Option<usize> {
        preview.headers().iter().position(|header| header == name)
    }

    fn keys(&mut self, ui: &Ui, source: &PreviewSource) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let (next, previous, original) = ui.input_mut(|input| {
            (
                input.consume_shortcut(&Self::NEXT_KEY),
                input.consume_shortcut(&Self::PREVIOUS_KEY),
                input.consume_shortcut(&Self::ORIGINAL_KEY),
            )
        });
        if original {
            self.original = !self.original;
        }
        if let Some(changed) = source.changed {
            if next {
                self.step(changed, true);
            }
            if previous {
                self.step(changed, false);
            }
        }
    }

    fn view_switch(&mut self, ui: &mut Ui, says: &ReadingTexts) {
        ui.selectable_value(&mut self.original, false, says.as_read);
        ui.selectable_value(&mut self.original, true, says.original)
            .on_hover_text(says.original_hint);
    }

    fn change_controls(
        &mut self,
        ui: &mut Ui,
        says: &ReadingTexts,
        changed: Option<&ChangedCells>,
    ) {
        let Some(changed) = changed.filter(|changed| changed.count() > 0) else {
            ui.weak(says.no_changes);
            return;
        };
        let position = self.change.map_or(0, |change| change + 1);
        ui.label(
            says.change_of
                .fill(&[&texts().number(position), &texts().number(changed.count())]),
        );
        if ui
            .small_button(Self::PREVIOUS)
            .on_hover_text(says.previous_change)
            .clicked()
        {
            self.step(changed, false);
        }
        if ui
            .small_button(Self::NEXT)
            .on_hover_text(says.next_change)
            .clicked()
        {
            self.step(changed, true);
        }
        if ui
            .checkbox(&mut self.only_changed, says.only_changed_rows)
            .changed()
            && self.only_changed
        {
            self.filter = None;
        }
        if let Some(filter) = &self.filter {
            ui.separator();
            ui.label(says.showing_rows_of.fill(&[&filter.label]));
            if ui.small_button(says.show_all_rows).clicked() {
                self.filter = None;
            }
        }
    }

    fn step(&mut self, changed: &ChangedCells, forward: bool) {
        let count = changed.count();
        if count == 0 {
            return;
        }
        let change = match self.change {
            None if forward => 0,
            None => count - 1,
            Some(change) if forward => (change + 1) % count,
            Some(change) => (change + count - 1) % count,
        };
        let cell = match self.sort.order() {
            Some(order) => changed.stops_in(order)[change],
            None => changed.stops[change],
        };
        self.change = Some(change);
        self.selected = Some(cell);
        self.jump_to = Some(cell);
        if self
            .filter
            .as_ref()
            .is_some_and(|filter| filter.rows.binary_search(&cell.row).is_err())
        {
            self.filter = None;
        }
    }

    fn shown_rows<'a>(
        filter: Option<&'a RowFilter>,
        only_changed: bool,
        source: &PreviewSource<'a>,
    ) -> ShownRows<'a> {
        match (filter, source.changed) {
            (Some(filter), _) => ShownRows::Only(&filter.rows),
            (None, Some(changed)) if only_changed => ShownRows::Only(&changed.rows),
            _ => ShownRows::All(source.preview.rows()),
        }
    }

    /// The column names over the grid, scrolled sideways with it; returns the one clicked.
    fn header_line(&self, ui: &mut Ui, preview: &ReadingPreview) -> Option<String> {
        let mut clicked = None;
        ScrollArea::horizontal()
            .id_salt("preview_header")
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
            .scroll_source(ScrollSource::NONE)
            .horizontal_scroll_offset(self.horizontal_offset)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    self.sort.row_number_heading(ui, Self::ROW_NUMBER_WIDTH);
                    for field in 0..preview.widest_row() {
                        let name = preview
                            .column_at(field)
                            .and_then(|column| preview.headers().get(column));
                        let Some(name) = name else {
                            fixed_width(ui, Self::CELL_WIDTH, Label::new(""));
                            continue;
                        };
                        let marked = self.sort.marked(name, name);
                        if heading(ui, Self::CELL_WIDTH, marked).clicked() {
                            clicked = Some(name.clone());
                        }
                    }
                });
            });
        clicked
    }

    fn grid(&mut self, ui: &mut Ui, source: &PreviewSource) -> Option<usize> {
        let row_height = ui.spacing().interact_size.y;
        let row_step = row_height + ui.spacing().item_spacing.y;
        let filter = self.filter.take();
        let shown = Self::shown_rows(filter.as_ref(), self.only_changed, source);
        let back_to_top = self.sort.takes_back_to_top();
        let mut sort = std::mem::take(&mut self.sort);
        let shown = match sort.arranged(shown.selection()) {
            Some(sorted) => ShownRows::Sorted(sorted),
            None => shown,
        };
        let shows_all = matches!(shown, ShownRows::All(_));
        let jump = self
            .jump_to
            .and_then(|cell| Some((shown.position_of(cell.row)?, cell.field)));
        let mut area = ScrollArea::both()
            .id_salt("preview_grid")
            .auto_shrink(false);
        if let Some((position, field)) = jump {
            let top = position.saturating_sub(Self::CONTEXT_ROWS) as f32 * row_step;
            let left = field.saturating_sub(1) as f32 * Self::CELL_WIDTH;
            area = area.scroll_offset(Vec2::new(left, top));
        } else if back_to_top {
            area = area.vertical_scroll_offset(0.0);
        }
        let mut chosen = None;
        let output = area.show_rows(ui, row_height, shown.len(), |ui, positions| {
            for position in positions {
                let row = shown.row(position);
                chosen = chosen.or(self.row(ui, source, row));
            }
        });
        self.filter = filter;
        self.sort = sort;
        self.jump_to = None;
        self.horizontal_offset = output.state.clamped_offset().x;
        if shows_all && let Some(changed) = source.changed {
            Self::scroll_marks(ui, output.inner_rect, changed);
        }
        chosen
    }

    fn row(&mut self, ui: &mut Ui, source: &PreviewSource, row: usize) -> Option<usize> {
        let says = &texts().reading;
        let preview = source.preview;
        let role = preview.role(row);
        let cells = preview.row(row).unwrap_or_default();
        ui.horizontal(|ui| {
            let number = (row + 1).to_string();
            let (text, note) = match role {
                RowRole::Header => (
                    RichText::new(format!("{} {number}", Self::HEADER_MARK)).strong(),
                    Some(says.header_mark),
                ),
                RowRole::AboveHeader | RowRole::LeftOut => {
                    (RichText::new(number).weak(), Some(says.left_out))
                }
                RowRole::Data(_) | RowRole::Unread => (RichText::new(number), None),
            };
            let hint = note.map_or(says.make_header_hint.to_string(), |note| {
                format!("{note}\n{}", says.make_header_hint)
            });
            let chosen = fixed_width(
                ui,
                Self::ROW_NUMBER_WIDTH,
                Label::new(text).sense(Sense::click()),
            )
            .inner
            .on_hover_text(hint)
            .clicked();
            let greyed = matches!(role, RowRole::AboveHeader | RowRole::LeftOut);
            for (field, cell) in cells.iter().enumerate() {
                let here = FileCell { row, field };
                let candidate = match (source.candidate, cell.column) {
                    (Some(candidate), Some(column)) if matches!(role, RowRole::Data(_)) => {
                        Some(candidate.prepare(column, cell.prepared.clone(), |_| {}))
                            .filter(|after| *after != cell.prepared)
                    }
                    _ => None,
                };
                let shown = match (&candidate, self.original) {
                    (_, true) => &cell.as_read,
                    (Some(after), false) => after,
                    (None, false) => &cell.prepared,
                };
                let tint = if candidate.is_some() {
                    ui.visuals()
                        .warn_fg_color
                        .gamma_multiply(Self::CANDIDATE_TINT)
                } else if cell.is_changed() {
                    ui.visuals()
                        .selection
                        .bg_fill
                        .gamma_multiply(Self::CHANGED_TINT)
                } else {
                    Color32::TRANSPARENT
                };
                let job = Self::cell_text(ui, shown, greyed || cell.column.is_none());
                let background = ui.painter().add(Shape::Noop);
                let shown_cell = fixed_width(
                    ui,
                    Self::CELL_WIDTH,
                    Label::new(job).truncate().sense(Sense::click()),
                );
                let cell_rect = shown_cell.response.rect;
                ui.painter()
                    .set(background, Shape::rect_filled(cell_rect, 0.0, tint));
                if self.selected == Some(here) {
                    ui.painter().rect_stroke(
                        cell_rect,
                        0.0,
                        Stroke::new(1.0, ui.visuals().selection.bg_fill),
                        eframe::egui::StrokeKind::Inside,
                    );
                }
                if shown_cell.inner.clicked() {
                    self.selected = Some(here);
                }
            }
            chosen.then_some(row)
        })
        .inner
    }

    /// A label at the start of a space of fixed width, so that the columns line up.
    /// A cell's text with characters that cannot be seen shown as `·` in the warning colour.
    fn cell_text(ui: &Ui, text: &str, greyed: bool) -> LayoutJob {
        let visuals = ui.visuals();
        let font = TextStyle::Monospace.resolve(ui.style());
        let colour = if greyed {
            visuals.weak_text_color()
        } else {
            visuals.text_color()
        };
        let plain = TextFormat::simple(font, colour);
        let hidden = TextFormat {
            color: visuals.warn_fg_color,
            ..plain.clone()
        };
        let mut job = LayoutJob::default();
        for character in text.chars() {
            let (shown, format) = if is_unseen(character) {
                (Self::HIDDEN_CHARACTER, &hidden)
            } else {
                (character, &plain)
            };
            job.append(shown.encode_utf8(&mut [0; 4]), 0.0, format.clone());
        }
        job
    }

    /// Marks beside the scroll bar where rows have changes, so their spread shows at a glance.
    fn scroll_marks(ui: &Ui, area: Rect, changed: &ChangedCells) {
        let colour = ui.visuals().selection.bg_fill;
        let painter = ui.painter();
        for mark in &changed.marks {
            let y = area.top() + mark * area.height();
            let rect = Rect::from_min_size(
                eframe::egui::pos2(area.right() - Self::MARK_WIDTH, y),
                Vec2::new(Self::MARK_WIDTH, Self::MARK_HEIGHT),
            );
            painter.rect_filled(rect, 0.0, colour);
        }
    }

    /// The selected cell before and after the preparation, hidden characters named.
    fn detail_strip(&self, ui: &mut Ui, says: &ReadingTexts, source: &PreviewSource) {
        let preview = source.preview;
        let Some(cell) = self.selected.filter(|cell| cell.row < preview.rows()) else {
            ui.weak(says.choose_a_cell);
            return;
        };
        let Some(field) = preview
            .row(cell.row)
            .ok()
            .and_then(|cells| cells.into_iter().nth(cell.field))
        else {
            ui.weak(says.choose_a_cell);
            return;
        };
        let column = field
            .column
            .and_then(|column| preview.headers().get(column))
            .cloned()
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.strong(says.row_and_column.fill(&[&(cell.row + 1), &column]));
            ui.monospace(visible(&field.as_read));
            if field.is_changed() {
                ui.label(Self::ARROW);
                ui.monospace(visible(&field.prepared));
            }
            let candidate = source
                .candidate
                .zip(field.column)
                .map(|(candidate, column)| {
                    candidate.prepare(column, field.prepared.clone(), |_| {})
                })
                .filter(|after| *after != field.prepared);
            if let Some(after) = candidate {
                ui.label(Self::ARROW);
                ui.label(
                    RichText::new(visible(&after))
                        .monospace()
                        .color(ui.visuals().warn_fg_color),
                );
            }
        });
    }
}
