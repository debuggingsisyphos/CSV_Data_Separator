use crate::background::{Background, Wanted};
use crate::language::texts;
use crate::widgets::fixed_width;
use eframe::egui::{CursorIcon, Label, Response, RichText, Sense, Ui, Vec2};
use splitter_core::{RowOrder, SortDirection};

/// The column a table is sorted by.
#[derive(Clone, PartialEq)]
pub struct SortedBy<C> {
    pub column: C,
    pub direction: SortDirection,
}

/// Some rows of the table in its order, kept until other rows are shown.
struct Arranged {
    rows: Vec<usize>,
    in_order: Vec<usize>,
}

/// Sorting a table by a click on a column name: ascending, descending, then the order of the
/// file again. The order is worked out on a thread of its own; until it arrives the table keeps
/// the one it has.
pub struct TableSort<C> {
    chosen: Option<SortedBy<C>>,
    order: Option<RowOrder>,
    sorting: Option<Background<RowOrder>>,
    arranged: Option<Arranged>,
    back_to_top: bool,
}

impl<C> Default for TableSort<C> {
    fn default() -> Self {
        Self {
            chosen: None,
            order: None,
            sorting: None,
            arranged: None,
            back_to_top: false,
        }
    }
}

impl<C: Clone + PartialEq> TableSort<C> {
    const ASCENDING_MARK: &'static str = "⬆";
    const DESCENDING_MARK: &'static str = "⬇";

    pub fn chosen(&self) -> Option<&SortedBy<C>> {
        self.chosen.as_ref()
    }

    pub fn is_sorting(&self) -> bool {
        self.sorting.as_ref().is_some_and(Background::is_running)
    }

    /// The order the table is shown in; `None` for the order of the file.
    pub fn order(&self) -> Option<&RowOrder> {
        self.order.as_ref()
    }

    /// Goes on to the next order of a column.
    pub fn choose_next(&mut self, column: C) {
        let direction = match &self.chosen {
            Some(sorted) if sorted.column == column => match sorted.direction {
                SortDirection::Ascending => Some(SortDirection::Descending),
                SortDirection::Descending => None,
            },
            _ => Some(SortDirection::Ascending),
        };
        let chosen = direction.map(|direction| SortedBy { column, direction });
        if chosen.is_none() {
            self.clear();
        }
        self.chosen = chosen;
        self.sorting = None;
        self.back_to_top = true;
    }

    /// Back to the order of the file.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Sorts again after the values changed; the rows are the same, so they keep their places
    /// until the new order arrives.
    pub fn values_changed(&mut self) {
        self.sorting = None;
    }

    /// Sorts again after the rows changed, which the order so far no longer fits.
    pub fn rows_changed(&mut self) {
        self.sorting = None;
        self.set_order(None);
    }

    fn set_order(&mut self, order: Option<RowOrder>) {
        self.order = order;
        self.arranged = None;
    }

    /// Starts the sorting that is due and takes up an order that has arrived.
    pub fn follow<W>(&mut self, ui: &Ui, work: impl FnOnce(SortedBy<C>) -> W)
    where
        W: FnOnce(Wanted) -> Option<RowOrder> + Send + 'static,
    {
        let Some(chosen) = &self.chosen else {
            return;
        };
        let sorting = self
            .sorting
            .get_or_insert_with(|| Background::start(work(chosen.clone())));
        if let Some(order) = sorting.arrived(ui) {
            self.set_order(Some(order));
        }
    }

    /// The rows to show in the chosen order, out of these or of all rows; `None` while the
    /// table is in the order of the file.
    pub fn arranged(&mut self, rows: Option<&[usize]>) -> Option<&[usize]> {
        let order = self.order.as_ref()?;
        let Some(rows) = rows else {
            return Some(order.rows());
        };
        if self
            .arranged
            .as_ref()
            .is_none_or(|arranged| arranged.rows != rows)
        {
            self.arranged = Some(Arranged {
                in_order: order.of_these(rows),
                rows: rows.to_vec(),
            });
        }
        self.arranged
            .as_ref()
            .map(|arranged| arranged.in_order.as_slice())
    }

    /// Whether the table was just sorted and should start from its first row; true once.
    pub fn takes_back_to_top(&mut self) -> bool {
        std::mem::take(&mut self.back_to_top)
    }

    /// The name of a column, marked while the table is sorted by it.
    pub fn marked(&self, name: &str, column: &C) -> RichText {
        let direction = self
            .chosen
            .as_ref()
            .filter(|sorted| sorted.column == *column)
            .map(|sorted| sorted.direction);
        let marked = match direction {
            Some(SortDirection::Ascending) => format!("{} {name}", Self::ASCENDING_MARK),
            Some(SortDirection::Descending) => format!("{} {name}", Self::DESCENDING_MARK),
            None => name.to_string(),
        };
        RichText::new(marked).strong()
    }

    /// The heading over the row numbers: a spinner while the table is being sorted.
    pub fn row_number_heading(&self, ui: &mut Ui, width: f32) {
        let size = Vec2::new(width, ui.spacing().interact_size.y);
        ui.allocate_ui(size, |ui| {
            ui.set_width(width);
            if self.is_sorting() {
                ui.spinner();
            }
        });
    }
}

/// A column name to click for sorting.
pub fn heading(ui: &mut Ui, width: f32, name: RichText) -> Response {
    let label = Label::new(name).truncate().sense(Sense::click());
    fixed_width(ui, width, label)
        .inner
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(texts().sort_hint)
}
