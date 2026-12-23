use crate::column_inspection::ColumnInspection;
use crate::graphics::ViewDot;
use crate::language::{ColumnCheckTexts, texts};
use crate::profile_view::ProfileViewPanel;
use crate::widgets::VALUE_SEPARATOR;
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Button, Key, Label, Modifiers, RichText, ScrollArea, TextFormat, TextStyle, Ui,
    scroll_area::ScrollBarVisibility,
};
use splitter_core::{CharacterIssue, RowFilter, Span};

/// A column being judged: its values on the left, a view of its profile on the right.
pub struct ColumnPage<'a> {
    pub inspection: &'a mut ColumnInspection,
}

impl ColumnPage<'_> {
    const ROW_NUMBER_WIDTH: f32 = 56.0;
    const ROW_SPACING: f32 = 4.0;
    const HIDDEN_SPACE: char = '·';
    const VISIBLE_ISSUES: [CharacterIssue; 4] = [
        CharacterIssue::LeadingSpace,
        CharacterIssue::TrailingSpace,
        CharacterIssue::DoubleSpace,
        CharacterIssue::NoBreakSpace,
    ];
    pub const KEEP_KEY: Key = Key::K;

    fn says() -> &'static ColumnCheckTexts {
        &texts().column_check
    }

    pub fn summary(ui: &mut Ui, inspection: &ColumnInspection) {
        let profile = inspection.profile();
        let summary = Self::says().column_summary.fill(&[
            &texts().rows.of(profile.rows()),
            &texts().number(profile.rows() - profile.filled_rows()),
            &texts().number(profile.frequent().distinct()),
        ]);
        ui.label(summary);
    }

    pub fn values(&mut self, ui: &mut Ui) {
        let says = Self::says();
        let inspection = &mut *self.inspection;
        let total = inspection.profile().rows();
        let shown = inspection.shown_rows();
        ui.horizontal(|ui| {
            ui.label(RichText::new(says.values_title).strong());
            if inspection.filter().is_none() {
                ui.weak(says.all_rows.fill(&[&texts().rows.of(total)]));
                return;
            }
            ui.weak(
                says.rows_of
                    .fill(&[&texts().number(shown), &texts().rows.of(total)]),
            );
            let chip = RichText::new(says.show_all_rows).color(ui.visuals().warn_fg_color);
            let chip = Button::new(chip).fill(ui.visuals().widgets.inactive.bg_fill);
            if ui.add(chip).on_hover_text(says.clear_filter_hint).clicked() {
                inspection.set_filter(None);
            }
        });
        let visible = &inspection.visible;
        let note = if shown == 0 {
            says.no_row_matches.to_string()
        } else {
            says.visible_rows.fill(&[
                &texts().number(visible.start + 1),
                &texts().number(visible.end),
                &texts().number(shown),
            ])
        };
        ui.label(RichText::new(note).small().weak())
            .on_hover_text(says.whitespace_hint);
        ui.separator();
        let row_height = ui.text_style_height(&TextStyle::Monospace) + Self::ROW_SPACING;
        let mut visible = inspection.visible.clone();
        let filter = inspection.filter().cloned();
        ScrollArea::vertical()
            .id_salt((
                "values",
                inspection.profile().column(),
                format!("{filter:?}"),
            ))
            .auto_shrink(false)
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysVisible)
            .show_rows(ui, row_height, inspection.shown_rows(), |ui, places| {
                visible = places.clone();
                for place in places {
                    let row = inspection.shown_row(place);
                    let value = &inspection.profile().values()[row];
                    ui.horizontal(|ui| {
                        let number = RichText::new(texts().number(row + 1)).small().weak();
                        ui.add_sized([Self::ROW_NUMBER_WIDTH, row_height], Label::new(number));
                        let marks = filter
                            .as_ref()
                            .map(|filter| filter.marks(value))
                            .unwrap_or_default();
                        ui.add(Label::new(Self::value_text(ui, value, &marks)).truncate());
                    });
                }
            });
        if visible != inspection.visible {
            inspection.visible = visible;
            ui.ctx().request_repaint();
        }
    }

    /// The value as written, with spaces easy to miss made visible and the filter's parts marked.
    fn value_text(ui: &Ui, value: &str, marks: &[Span]) -> LayoutJob {
        let visuals = ui.visuals();
        let font = TextStyle::Monospace.resolve(ui.style());
        let mut job = LayoutJob::default();
        if value.trim().is_empty() {
            let format = TextFormat::simple(
                TextStyle::Body.resolve(ui.style()),
                visuals.weak_text_color(),
            );
            job.append(Self::says().empty_value, 0.0, format);
            return job;
        }
        let hidden: Vec<Span> = Self::VISIBLE_ISSUES
            .iter()
            .flat_map(|issue| issue.spans(value))
            .collect();
        let inside = |spans: &[Span], index: usize| spans.iter().any(|span| span.contains(&index));
        let plain = TextFormat::simple(font.clone(), visuals.text_color());
        let marked = TextFormat {
            color: visuals.warn_fg_color,
            background: visuals.widgets.inactive.bg_fill,
            ..plain.clone()
        };
        let space = TextFormat::simple(font, visuals.warn_fg_color);
        for (index, character) in value.char_indices() {
            let (shown, format) = if inside(&hidden, index) {
                (Self::HIDDEN_SPACE, &space)
            } else if inside(marks, index) {
                (character, &marked)
            } else {
                (character, &plain)
            };
            job.append(shown.encode_utf8(&mut [0; 4]), 0.0, format.clone());
        }
        job
    }

    pub fn views(&mut self, ui: &mut Ui) {
        let says = Self::says();
        let inspection = &mut *self.inspection;
        let count = inspection.views().len();
        let current = inspection.current_index();
        ui.horizontal_wrapped(|ui| {
            let previous = ui
                .add_enabled(current > 0, Button::new("‹"))
                .on_hover_text(says.previous_view)
                .clicked();
            let mut chosen = None;
            for (index, view) in inspection.views().iter().enumerate() {
                let dot = ViewDot {
                    has_findings: inspection.profile().has_findings(*view),
                    seen: inspection.is_seen(index),
                    current: index == current,
                };
                if ui.add(dot).on_hover_text(says.view(*view)).clicked() {
                    chosen = Some(index);
                }
            }
            let next = ui
                .add_enabled(current + 1 < count, Button::new("›"))
                .on_hover_text(says.next_view)
                .clicked();
            if let Some(view) = inspection.current_view() {
                ui.label(RichText::new(says.view(view)).strong());
                ui.weak(says.view_number.fill(&[&(current + 1), &count]));
            }
            if previous {
                inspection.previous_view();
            } else if next {
                inspection.next_view();
            } else if let Some(index) = chosen {
                inspection.show_view(index);
            }
        });
        ui.separator();
        let Some(view) = inspection.current_view() else {
            return;
        };
        let clicked = ScrollArea::vertical()
            .id_salt(("view", inspection.profile().column(), current))
            .auto_shrink(false)
            .show(ui, |ui| {
                ProfileViewPanel {
                    profile: inspection.profile(),
                    filter: inspection.filter(),
                }
                .show(ui, view)
            })
            .inner;
        if let Some(filter) = clicked {
            inspection.toggle_filter(filter);
        }
    }

    /// How far the column is, or what is in it to split, and how many views were looked at.
    pub fn decision_note(inspection: &ColumnInspection, started: bool) -> String {
        let says = Self::says();
        let sentence = if started {
            says.splitting_started
        } else if inspection.profile().packed_part().is_some() {
            says.several_parts
        } else {
            says.stays_as_it_is
        };
        let seen = says
            .views_seen
            .fill(&[&inspection.seen_views(), &inspection.views().len()]);
        format!("{sentence}{VALUE_SEPARATOR}{seen}")
    }

    /// The shapes to expect in the next files, for a column that is kept as it is.
    pub fn expectation(ui: &mut Ui, inspection: &mut ColumnInspection) {
        let shapes: Vec<String> = inspection
            .profile()
            .shapes()
            .common()
            .map(|count| count.shape.compact_display())
            .collect();
        if shapes.is_empty() {
            return;
        }
        let says = Self::says();
        let listed = shapes.join(VALUE_SEPARATOR);
        ui.checkbox(
            &mut inspection.expect_shapes,
            says.expect_shapes.fill(&[&listed]),
        )
        .on_hover_text(says.expect_shapes_hint);
    }

    /// ← and → page through the views, Esc removes the filter.
    pub fn navigate(ui: &Ui, inspection: &mut ColumnInspection) {
        let (next, previous, clear) = ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Key::ArrowRight),
                input.consume_key(Modifiers::NONE, Key::ArrowLeft),
                input.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if next {
            inspection.next_view();
        }
        if previous {
            inspection.previous_view();
        }
        if clear {
            inspection.set_filter(None::<RowFilter>);
        }
    }
}
