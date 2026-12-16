use crate::column_inspection::ColumnInspection;
use crate::graphics::{Mark, ViewDot};
use crate::language::{ColumnCheckTexts, texts};
use crate::profile_view::ProfileViewPanel;
use crate::widgets::{VALUE_SEPARATOR, prominent_button, shortened};
use eframe::egui::text::LayoutJob;
use eframe::egui::{
    Align, Button, Frame, Key, Label, Layout, Modifiers, RichText, ScrollArea, TextFormat,
    TextStyle, Ui, scroll_area::ScrollBarVisibility,
};
use splitter_core::{Answer, CharacterIssue, RowFilter, Span, Suggestion};

/// What the analyst decides about a column in its check.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ColumnDecision {
    Keep,
    Split,
}

/// A column being judged: its values on the left, a view of its profile on the right, the
/// suggestions and the decision below.
pub struct ColumnPage<'a> {
    pub inspection: &'a mut ColumnInspection,
}

impl ColumnPage<'_> {
    const ROW_NUMBER_WIDTH: f32 = 56.0;
    const ROW_SPACING: f32 = 4.0;
    const EXAMPLE_PADDING: &'static str = " ";
    const EXAMPLE_CHARS: usize = 32;
    const HIDDEN_SPACE: char = '·';
    const VISIBLE_ISSUES: [CharacterIssue; 4] = [
        CharacterIssue::LeadingSpace,
        CharacterIssue::TrailingSpace,
        CharacterIssue::DoubleSpace,
        CharacterIssue::NoBreakSpace,
    ];
    pub const KEEP_KEY: Key = Key::K;
    pub const SPLIT_KEY: Key = Key::Enter;

    fn says() -> &'static ColumnCheckTexts {
        &texts().column_check
    }

    pub fn summary(ui: &mut Ui, inspection: &ColumnInspection) {
        let profile = inspection.profile();
        let summary = Self::says().column_summary.fill(&[
            &texts().number(profile.rows()),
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
                ui.weak(says.all_rows.fill(&[&texts().number(total)]));
                return;
            }
            ui.weak(
                says.rows_of
                    .fill(&[&texts().number(shown), &texts().number(total)]),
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

    fn seen_note(ui: &mut Ui, inspection: &ColumnInspection) {
        let note = Self::says()
            .views_seen
            .fill(&[&inspection.seen_views(), &inspection.views().len()]);
        if inspection.has_seen_all() {
            ui.add(Mark::Done);
            ui.weak(note);
        } else {
            ui.label(RichText::new(note).color(ui.visuals().warn_fg_color));
        }
    }

    pub fn suggestions(&mut self, ui: &mut Ui) {
        let says = Self::says();
        let suggestions = self.inspection.suggestions();
        if suggestions.is_empty() {
            return;
        }
        ui.horizontal(|ui| {
            let title = format!("{} ({})", says.suggestions_title, suggestions.all().len());
            ui.label(RichText::new(title).strong());
            ui.weak(says.suggestions_note);
        });
        let column = self.inspection.profile().column().to_string();
        let shown = suggestions.shown().to_vec();
        let hidden = suggestions.hidden();
        let mut answered = None;
        let mut opened = None;
        for (index, suggestion) in shown.iter().enumerate() {
            Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut answer = suggestion.answer;
                        let change = says.change(suggestion.rule, &column);
                        ui.selectable_value(&mut answer, Answer::Change, change);
                        ui.selectable_value(&mut answer, Answer::Leave, says.leave);
                        if answer != suggestion.answer {
                            answered = Some((index, answer));
                        }
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            if self.evidence(ui, suggestion) {
                                opened = Some(index);
                            }
                        });
                    });
                });
            });
        }
        if hidden > 0 {
            ui.weak(says.weaker_suggestions.of(hidden));
        }
        if let Some((index, answer)) = answered {
            self.inspection.answer(index, answer);
        }
        if let Some(index) = opened {
            self.inspection.show_suggestion(index);
        }
    }

    /// What a suggestion found and its examples; returns whether its view was asked for.
    fn evidence(&self, ui: &mut Ui, suggestion: &Suggestion) -> bool {
        let says = Self::says();
        let finding = says.finding(&suggestion.finding, &suggestion.rows, |count| {
            texts().number(count)
        });
        ui.label(RichText::new(finding).strong());
        ui.horizontal_wrapped(|ui| {
            let rule = format!("{} {} ·", says.rule_prefix, says.rule(suggestion.rule));
            ui.label(RichText::new(rule).small().weak());
            let visuals = ui.visuals().clone();
            for example in &suggestion.examples {
                let example = shortened(example, Self::EXAMPLE_CHARS);
                let padded = format!("{pad}{example}{pad}", pad = Self::EXAMPLE_PADDING);
                ui.label(
                    RichText::new(padded)
                        .monospace()
                        .color(visuals.warn_fg_color)
                        .background_color(visuals.widgets.inactive.bg_fill),
                );
            }
            if suggestion.rule == splitter_core::Rule::ZeroAmounts {
                ui.weak(says.zero_amounts_detail);
            }
            let see = format!("{} {}", says.see, says.view(suggestion.rule.view()));
            ui.link(see).clicked()
        })
        .inner
    }

    /// The sentence about the chosen changes and the two ways on; the way the answers point to
    /// is the prominent one.
    pub fn decision(
        ui: &mut Ui,
        inspection: Option<&mut ColumnInspection>,
        can_split: bool,
    ) -> Option<ColumnDecision> {
        let changes = inspection
            .as_ref()
            .map_or(0, |inspection| inspection.changes());
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (split, keep) = if changes > 0 {
                    let split = Self::split_button(ui, true, can_split);
                    (split, Self::keep_button(ui, false))
                } else {
                    let keep = Self::keep_button(ui, true);
                    (Self::split_button(ui, false, can_split), keep)
                };
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    Self::decision_note(ui, inspection, changes);
                });
                if split {
                    Some(ColumnDecision::Split)
                } else {
                    keep.then_some(ColumnDecision::Keep)
                }
            })
            .inner
        })
        .inner
    }

    fn decision_note(ui: &mut Ui, inspection: Option<&mut ColumnInspection>, changes: usize) {
        let says = Self::says();
        let sentence = match changes {
            0 => says.nothing_chosen.to_string(),
            _ => says.changes_chosen.fill(&[&says.changes.of(changes)]),
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(sentence).strong());
            if let Some(inspection) = inspection.as_deref() {
                Self::seen_note(ui, inspection);
            }
        });
        match inspection {
            Some(inspection) if changes == 0 => Self::expectation(ui, inspection),
            Some(_) => {
                ui.weak(says.changes_waiting);
            }
            None => {
                ui.weak(says.reading_column);
            }
        }
    }

    fn split_button(ui: &mut Ui, prominent: bool, can_split: bool) -> bool {
        let says = Self::says();
        let (button, hint) = if prominent {
            (
                prominent_button(ui, says.go_to_values),
                says.go_to_values_hint,
            )
        } else {
            (Button::new(says.split_anyway), texts().split_hint)
        };
        ui.add_enabled(can_split, button.shortcut_text(Self::SPLIT_KEY.name()))
            .on_hover_text(hint)
            .clicked()
    }

    fn keep_button(ui: &mut Ui, prominent: bool) -> bool {
        let says = Self::says();
        let button = if prominent {
            prominent_button(ui, says.keep_and_next)
        } else {
            Button::new(says.leave)
        };
        ui.add(button.shortcut_text(Self::KEEP_KEY.name()))
            .on_hover_text(says.keep_and_next_hint)
            .clicked()
    }

    fn expectation(ui: &mut Ui, inspection: &mut ColumnInspection) {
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
