use crate::language::texts;
use splitter_core::{
    Answer, ColumnCheck, ColumnProfile, ColumnSuffixes, ColumnVerdict, FileColumns, PreparedStep,
    ProfileView, RowFilter, Suggestions,
};
use std::ops::Range;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

/// The columns of a file profiled one after another in the background, so that the file shows
/// at once and each column's findings arrive when they are ready.
pub struct BackgroundChecks {
    received: Receiver<(String, ColumnCheck)>,
}

impl BackgroundChecks {
    pub fn start(columns: FileColumns, order: Vec<String>) -> Self {
        let (sender, received) = channel();
        thread::spawn(move || {
            for column in order {
                let Some(check) = columns.check(&column) else {
                    continue;
                };
                if sender.send((column, check)).is_err() {
                    return;
                }
            }
        });
        Self { received }
    }

    pub fn arrived(&self) -> Vec<(String, ColumnCheck)> {
        self.received.try_iter().collect()
    }

    pub fn wait_for_all(&self) -> Vec<(String, ColumnCheck)> {
        self.received.iter().collect()
    }
}

/// How the analyst looks at one column: which views were opened, which rows are shown, and how
/// each suggestion is answered.
pub struct ColumnInspection {
    check: ColumnCheck,
    views: Vec<ProfileView>,
    current: usize,
    seen: Vec<bool>,
    filter: Option<RowFilter>,
    filtered_rows: Vec<usize>,
    pub visible: Range<usize>,
    pub expect_shapes: bool,
}

impl ColumnInspection {
    pub fn new(check: ColumnCheck) -> Self {
        let views = check.profile.views();
        let mut inspection = Self {
            seen: vec![false; views.len()],
            views,
            current: 0,
            filter: None,
            filtered_rows: Vec::new(),
            visible: 0..0,
            expect_shapes: true,
            check,
        };
        inspection.show_view(0);
        inspection
    }

    pub fn profile(&self) -> &ColumnProfile {
        &self.check.profile
    }

    pub fn suggestions(&self) -> &Suggestions {
        &self.check.suggestions
    }

    pub fn answer(&mut self, suggestion: usize, answer: Answer) {
        if let Some(answered) = self.check.suggestions.all_mut().get_mut(suggestion) {
            answered.answer = answer;
        }
    }

    pub fn views(&self) -> &[ProfileView] {
        &self.views
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    pub fn current_view(&self) -> Option<ProfileView> {
        self.views.get(self.current).copied()
    }

    pub fn show_view(&mut self, index: usize) {
        if let Some(seen) = self.seen.get_mut(index) {
            *seen = true;
            self.current = index;
        }
    }

    pub fn next_view(&mut self) {
        self.show_view(self.current + 1);
    }

    pub fn previous_view(&mut self) {
        if let Some(previous) = self.current.checked_sub(1) {
            self.show_view(previous);
        }
    }

    pub fn is_seen(&self, index: usize) -> bool {
        self.seen.get(index).copied().unwrap_or_default()
    }

    pub fn seen_views(&self) -> usize {
        self.seen.iter().filter(|seen| **seen).count()
    }

    pub fn has_seen_all(&self) -> bool {
        self.seen_views() == self.views.len()
    }

    /// Opens the view that shows what the suggestion found, filtered to its rows.
    pub fn show_suggestion(&mut self, suggestion: usize) {
        let Some(found) = self.check.suggestions.all().get(suggestion) else {
            return;
        };
        let (view, filter) = (found.rule.view(), found.filter.clone());
        if let Some(index) = self.views.iter().position(|known| *known == view) {
            self.show_view(index);
        }
        self.set_filter(Some(filter));
    }

    pub fn filter(&self) -> Option<&RowFilter> {
        self.filter.as_ref()
    }

    /// A second click on the same filter removes it.
    pub fn toggle_filter(&mut self, filter: RowFilter) {
        let is_same = self.filter.as_ref() == Some(&filter);
        self.set_filter((!is_same).then_some(filter));
    }

    pub fn set_filter(&mut self, filter: Option<RowFilter>) {
        self.filtered_rows = filter
            .as_ref()
            .map(|filter| self.check.profile.rows_matching(filter))
            .unwrap_or_default();
        self.filter = filter;
    }

    pub fn shown_rows(&self) -> usize {
        match self.filter {
            Some(_) => self.filtered_rows.len(),
            None => self.check.profile.rows(),
        }
    }

    /// The row of the file shown at a place of the table.
    pub fn shown_row(&self, place: usize) -> usize {
        match self.filter {
            Some(_) => self.filtered_rows[place],
            None => place,
        }
    }

    pub fn changes(&self) -> usize {
        self.check
            .suggestions
            .all()
            .iter()
            .filter(|suggestion| suggestion.answer == Answer::Change)
            .count()
    }

    pub fn prepared_steps(&self) -> Vec<PreparedStep> {
        let column_check = &texts().column_check;
        let suffixes = ColumnSuffixes {
            note: column_check.note_suffix.to_string(),
            bracketed: column_check.bracketed_suffix.to_string(),
        };
        self.check
            .suggestions
            .prepared_steps(self.check.profile.column(), &suffixes)
    }

    /// Keeping the column, expecting its usual shapes in the next files if the analyst wants.
    pub fn keep_verdict(&self) -> ColumnVerdict {
        if self.expect_shapes {
            ColumnVerdict::keep_expecting(self.check.profile.shapes().common_shapes())
        } else {
            ColumnVerdict::keep()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use splitter_core::{RowContext, Rule};

    const DELIMITER: char = ';';

    fn inspection_of(values: &[&str]) -> ColumnInspection {
        let values: Vec<String> = values.iter().map(|value| value.to_string()).collect();
        let profile = ColumnProfile::of("Preis", values, DELIMITER);
        let suggestions = Suggestions::for_column(&profile, &RowContext::default());
        ColumnInspection::new(ColumnCheck {
            profile,
            suggestions,
        })
    }

    fn prices_with_placeholders() -> ColumnInspection {
        let mut values = vec!["12,50 €"; 40];
        values.extend(["k.A.", "k.A."]);
        inspection_of(&values)
    }

    #[test]
    fn the_first_view_is_open_and_seen_from_the_start() {
        let inspection = prices_with_placeholders();
        assert_eq!(inspection.current_index(), 0);
        assert_eq!(inspection.seen_views(), 1);
        assert!(!inspection.has_seen_all());
    }

    #[test]
    fn paging_through_the_views_marks_each_as_seen_and_stops_at_the_ends() {
        let mut inspection = prices_with_placeholders();
        inspection.previous_view();
        assert_eq!(inspection.current_index(), 0);
        for _ in 0..inspection.views().len() {
            inspection.next_view();
        }
        assert_eq!(inspection.current_index(), inspection.views().len() - 1);
        assert!(inspection.has_seen_all());
    }

    #[test]
    fn a_second_click_on_the_same_filter_shows_all_rows_again() {
        let mut inspection = prices_with_placeholders();
        let placeholders = RowFilter::Values(vec!["k.A.".to_string()]);
        inspection.toggle_filter(placeholders.clone());
        assert_eq!(inspection.shown_rows(), 2);
        assert_eq!(inspection.shown_row(0), 40);
        inspection.toggle_filter(placeholders);
        assert_eq!(inspection.shown_rows(), 42);
        assert_eq!(inspection.shown_row(5), 5);
    }

    #[test]
    fn opening_a_suggestion_shows_its_view_with_its_rows() {
        let mut inspection = prices_with_placeholders();
        let placeholders = inspection
            .suggestions()
            .all()
            .iter()
            .position(|suggestion| suggestion.rule == Rule::Placeholders)
            .expect("placeholders are found");
        inspection.show_suggestion(placeholders);
        assert_eq!(inspection.current_view(), Some(ProfileView::FrequentValues));
        assert_eq!(inspection.shown_rows(), 2);
    }

    #[test]
    fn answers_decide_which_changes_are_prepared() {
        let mut inspection = prices_with_placeholders();
        let changes = inspection.changes();
        assert_eq!(inspection.prepared_steps().len(), changes);
        for index in 0..inspection.suggestions().all().len() {
            inspection.answer(index, Answer::Leave);
        }
        assert_eq!(inspection.changes(), 0);
        assert!(inspection.prepared_steps().is_empty());
    }

    #[test]
    fn a_kept_column_expects_its_usual_shapes_only_when_asked_to() {
        let mut inspection = prices_with_placeholders();
        assert!(matches!(
            inspection.keep_verdict(),
            ColumnVerdict::Keep { expected } if !expected.is_empty()
        ));
        inspection.expect_shapes = false;
        assert_eq!(inspection.keep_verdict(), ColumnVerdict::keep());
    }
}
