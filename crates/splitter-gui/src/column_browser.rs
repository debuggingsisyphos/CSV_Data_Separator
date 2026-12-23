use crate::language::texts;
use crate::notices::InlineError;
use crate::widgets::{fixed_width, highlighted};
use eframe::egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use eframe::egui::{Button, Label, Panel, RichText, ScrollArea, Spinner, Ui};
use splitter_core::{
    FieldOutcome, FieldStatus, PreviewRow, PreviewRows, Problem, ReviewSession, RuleOutcomes,
    WholeColumn,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// Which rows the table shows: those of a filter (every row for `All`), or those the open
/// rule gives one value.
#[derive(Debug, Clone, PartialEq)]
enum ShownRows {
    Filter(PreviewRows),
    Value(String),
}

/// The rows of each filter and value, counted over the whole column on a thread of its own. A
/// newer count, or dropping this one, stops it.
struct OutcomeCount {
    outcomes: Option<RuleOutcomes>,
    arriving: Option<Receiver<RuleOutcomes>>,
    wanted: Arc<AtomicBool>,
}

impl OutcomeCount {
    const LOOK_AGAIN_AFTER: Duration = Duration::from_millis(100);

    fn start(column: &Arc<WholeColumn>) -> Self {
        let wanted = Arc::new(AtomicBool::new(true));
        let (sender, receiver) = channel();
        let counted = Arc::clone(column);
        let still_wanted = Arc::clone(&wanted);
        std::thread::spawn(move || {
            if let Some(outcomes) = counted.outcomes(|| still_wanted.load(Ordering::Relaxed)) {
                let _ = sender.send(outcomes);
            }
        });
        Self {
            outcomes: None,
            arriving: column.has_rule().then_some(receiver),
            wanted,
        }
    }

    fn follow(&mut self, ui: &Ui) {
        let Some(arriving) = &self.arriving else {
            return;
        };
        match arriving.try_recv() {
            Ok(outcomes) => {
                self.outcomes = Some(outcomes);
                self.arriving = None;
            }
            Err(_) => ui.ctx().request_repaint_after(Self::LOOK_AGAIN_AFTER),
        }
    }

    fn is_running(&self) -> bool {
        self.arriving.is_some()
    }
}

impl Drop for OutcomeCount {
    fn drop(&mut self) {
        self.wanted.store(false, Ordering::Relaxed);
    }
}

/// The review's view of the whole column: every row as the recipe and the open rule split it,
/// the filters with their counts over all rows, and the values the rule writes. The proposals are
/// found on a sample; this shows what they do to every row.
pub struct ColumnBrowser {
    column: Result<Arc<WholeColumn>, Box<Problem>>,
    count: Option<OutcomeCount>,
    shown: ShownRows,
    horizontal_offset: f32,
}

impl ColumnBrowser {
    const ROW_NUMBER_WIDTH: f32 = 64.0;
    const ORIGINAL_WIDTH: f32 = 340.0;
    const VALUE_WIDTH: f32 = 140.0;
    const RESIDUAL_WIDTH: f32 = 260.0;
    const VALUE_LIST_WIDTH: f32 = 260.0;

    pub fn of(session: &ReviewSession) -> Self {
        let column = Self::whole_column(session);
        Self {
            count: column.as_ref().ok().map(OutcomeCount::start),
            column,
            shown: ShownRows::Filter(PreviewRows::All),
            horizontal_offset: 0.0,
        }
    }

    fn whole_column(session: &ReviewSession) -> Result<Arc<WholeColumn>, Box<Problem>> {
        session
            .whole_column()
            .map(Arc::new)
            .map_err(|error| Box::new(error.problem()))
    }

    /// Takes up the session as it is after a decision or an edit: the filter stays, a value is
    /// let go of, since the rule's values may have changed.
    pub fn follow(&mut self, session: &ReviewSession) {
        self.column = Self::whole_column(session);
        self.count = self.column.as_ref().ok().map(OutcomeCount::start);
        if matches!(self.shown, ShownRows::Value(_)) || !self.has_rule() {
            self.shown = ShownRows::Filter(PreviewRows::All);
        }
    }

    fn has_rule(&self) -> bool {
        self.column.as_ref().is_ok_and(|column| column.has_rule())
    }

    fn outcomes(&self) -> Option<&RuleOutcomes> {
        self.count.as_ref()?.outcomes.as_ref()
    }

    /// Shows the filters, the table and the rule's values; true when a filter other than every
    /// row was chosen.
    pub fn show(&mut self, ui: &mut Ui, rule_column: Option<&str>) -> bool {
        if let Some(count) = &mut self.count {
            count.follow(ui);
        }
        let column = match &self.column {
            Ok(column) => Arc::clone(column),
            Err(problem) => {
                InlineError(Some(texts().problems.describe(problem))).show(ui);
                return false;
            }
        };
        let filtered = self.filter_row(ui, &column);
        if column.has_rule() {
            Panel::right("rule_values")
                .resizable(true)
                .default_size(Self::VALUE_LIST_WIDTH)
                .show(ui, |ui| self.value_list(ui));
        }
        self.table(ui, &column, rule_column);
        filtered
    }

    fn filter_row(&mut self, ui: &mut Ui, column: &WholeColumn) -> bool {
        let mut chosen = None;
        ui.horizontal(|ui| {
            ui.strong(texts().preview)
                .on_hover_text(texts().preview_hint);
            ui.separator();
            for filter in PreviewRows::ALL {
                let count = self.filter_count(filter, column);
                if filter == PreviewRows::Corrected && count.unwrap_or_default() == 0 {
                    continue;
                }
                let label = match count {
                    Some(count) => format!("{} {}", filter_label(filter), texts().number(count)),
                    None => filter_label(filter).to_string(),
                };
                let selected = self.shown == ShownRows::Filter(filter);
                let button = Button::selectable(selected, label);
                if ui.add_enabled(count.is_some(), button).clicked() {
                    chosen = Some(filter);
                }
            }
            if self.count.as_ref().is_some_and(OutcomeCount::is_running) {
                ui.add(Spinner::new());
                ui.weak(texts().counting_whole_column);
            }
        });
        let Some(filter) = chosen else {
            return false;
        };
        self.shown = ShownRows::Filter(filter);
        filter != PreviewRows::All
    }

    /// How many rows a filter shows; `None` while they are not counted yet.
    fn filter_count(&self, filter: PreviewRows, column: &WholeColumn) -> Option<usize> {
        if filter == PreviewRows::All {
            return Some(column.rows());
        }
        self.outcomes()?.rows_of(filter).map(<[usize]>::len)
    }

    fn value_list(&mut self, ui: &mut Ui) {
        ui.strong(texts().rule_values)
            .on_hover_text(texts().rule_values_hint);
        let Some(outcomes) = self.outcomes() else {
            ui.add(Spinner::new());
            return;
        };
        let values = outcomes.values();
        if values.is_empty() {
            ui.weak(texts().no_rule_values);
            return;
        }
        let mut chosen = None;
        let row_height = ui.spacing().interact_size.y;
        ScrollArea::vertical()
            .id_salt("rule_value_list")
            .auto_shrink(false)
            .show_rows(ui, row_height, values.len(), |ui, positions| {
                for value in &values[positions] {
                    ui.horizontal(|ui| {
                        let selected = self.shown == ShownRows::Value(value.value.clone());
                        let text = RichText::new(&value.value).monospace();
                        if ui.add(Button::selectable(selected, text)).clicked() {
                            chosen = Some(value.value.clone());
                        }
                        ui.weak(texts().number(value.rows.len()));
                    });
                }
            });
        if let Some(value) = chosen {
            let again = self.shown == ShownRows::Value(value.clone());
            self.shown = if again {
                ShownRows::Filter(PreviewRows::All)
            } else {
                ShownRows::Value(value)
            };
        }
    }

    /// The column rows the table shows, in order; `None` for every row.
    fn shown_rows(&self) -> Option<&[usize]> {
        match &self.shown {
            ShownRows::Filter(filter) => match self.outcomes() {
                Some(outcomes) => outcomes.rows_of(*filter),
                None if *filter == PreviewRows::All => None,
                None => Some(&[]),
            },
            ShownRows::Value(wanted) => Some(
                self.outcomes()
                    .and_then(|outcomes| {
                        outcomes
                            .values()
                            .iter()
                            .find(|value| value.value == *wanted)
                    })
                    .map_or(&[], |value| value.rows.as_slice()),
            ),
        }
    }

    fn table(&mut self, ui: &mut Ui, column: &WholeColumn, rule_column: Option<&str>) {
        let columns = column.columns();
        self.header(ui, column, &columns, rule_column);
        let shown = self.shown_rows();
        let count = shown.map_or(column.rows(), <[usize]>::len);
        if count == 0 {
            ui.weak(texts().no_rows_selected);
            return;
        }
        let row_height = ui.spacing().interact_size.y;
        let output = ScrollArea::both()
            .id_salt(("whole_column", format!("{:?}", self.shown)))
            .auto_shrink(false)
            .show_rows(ui, row_height, count, |ui, positions| {
                for position in positions {
                    let row = shown.map_or(position, |rows| rows[position]);
                    Self::row(ui, row, &column.row(row), rule_column.is_some());
                }
            });
        self.horizontal_offset = output.state.clamped_offset().x;
    }

    /// The column names over the table, scrolled sideways with it.
    fn header(
        &self,
        ui: &mut Ui,
        column: &WholeColumn,
        columns: &[String],
        rule_column: Option<&str>,
    ) {
        let (read, residual) = match column.rule_reads() {
            Some(read) => (read, texts().links.left_in.fill(&[&read])),
            None => (texts().original, column.residual_column().to_string()),
        };
        ScrollArea::horizontal()
            .id_salt("whole_column_header")
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
            .scroll_source(ScrollSource::NONE)
            .horizontal_scroll_offset(self.horizontal_offset)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(Self::ROW_NUMBER_WIDTH + ui.spacing().item_spacing.x);
                    let original = Label::new(RichText::new(read).strong());
                    fixed_width(ui, Self::ORIGINAL_WIDTH, original)
                        .inner
                        .on_hover_text(texts().original_hint);
                    for name in columns {
                        let name = Label::new(RichText::new(name).strong()).truncate();
                        fixed_width(ui, Self::VALUE_WIDTH, name);
                    }
                    if let Some(name) = rule_column {
                        let selection = ui.visuals().selection;
                        let name = RichText::new(name)
                            .strong()
                            .color(selection.stroke.color)
                            .background_color(selection.bg_fill);
                        fixed_width(ui, Self::VALUE_WIDTH, Label::new(name).truncate())
                            .inner
                            .on_hover_text(texts().proposed_column_hint);
                    }
                    let residual = Label::new(RichText::new(residual).strong()).truncate();
                    fixed_width(ui, Self::RESIDUAL_WIDTH, residual)
                        .inner
                        .on_hover_text(texts().residual_column_hint);
                });
            });
    }

    fn row(ui: &mut Ui, row: usize, shown: &PreviewRow, has_rule: bool) {
        ui.horizontal(|ui| {
            let number = RichText::new(texts().number(row + 1)).weak();
            fixed_width(ui, Self::ROW_NUMBER_WIDTH, Label::new(number));
            let original = highlighted(
                ui,
                shown.read_text(),
                &shown.proposal_spans,
                &shown.recipe_spans,
            );
            let cell = fixed_width(ui, Self::ORIGINAL_WIDTH, Label::new(original).truncate());
            if shown.extracted.is_some() {
                cell.inner.on_hover_text(&shown.original);
            }
            for value in &shown.values {
                Self::field(ui, Some(value), RichText::into);
            }
            if has_rule {
                Self::field(ui, shown.proposed.as_ref(), RichText::strong);
            }
            let residual = RichText::new(&shown.residual).weak();
            fixed_width(ui, Self::RESIDUAL_WIDTH, Label::new(residual).truncate());
        });
    }

    /// A value as `apply` writes it; where several values left it empty, the status in italics.
    fn field(
        ui: &mut Ui,
        field: Option<&FieldOutcome>,
        emphasis: impl FnOnce(RichText) -> RichText,
    ) {
        let text = match field {
            Some(field) if field.is_ambiguous() => {
                RichText::new(texts().field_status(FieldStatus::Ambiguous))
                    .italics()
                    .weak()
            }
            Some(field) => emphasis(RichText::new(&field.value)),
            None => RichText::new(""),
        };
        fixed_width(ui, Self::VALUE_WIDTH, Label::new(text).truncate());
    }
}

fn filter_label(filter: PreviewRows) -> &'static str {
    match filter {
        PreviewRows::All => texts().every_row,
        PreviewRows::WithoutMatch => texts().rows_without_match,
        PreviewRows::NeedingAttention => texts().rows_needing_attention,
        PreviewRows::Corrected => texts().rows_corrected,
    }
}
