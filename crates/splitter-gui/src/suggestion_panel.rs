use crate::column_inspection::ColumnInspection;
use crate::graphics::Mark;
use crate::language::{ColumnCheckTexts, texts};
use crate::widgets::shortened;
use eframe::egui::{Align, Frame, Layout, RichText, ScrollArea, Ui};
use splitter_core::{PreparationRule, Recipe, Rule, SuggestedAction, SuggestedStep, Suggestion};

/// What the analyst chose in the suggestions: take one, or take back what one added.
#[derive(Clone)]
pub enum SuggestionMove {
    Take(Box<Suggestion>),
    RemoveRule(PreparationRule),
    RemoveStep(SuggestedStep),
}

/// What was found in a column, each with the one click that acts on it and says in which step.
/// What was added stays in the list with its undo, read from the saved rules, so that it is
/// there again when the file is opened later.
pub struct SuggestionPanel<'a> {
    pub column: &'a str,
    pub inspection: Option<&'a mut ColumnInspection>,
    pub prepared_by: Vec<PreparationRule>,
    pub recipe: Option<Recipe>,
}

impl SuggestionPanel<'_> {
    const SHARE_OF_HEIGHT: f32 = 0.34;
    const EXAMPLE_PADDING: &'static str = " ";
    const EXAMPLE_CHARS: usize = 32;

    fn says() -> &'static ColumnCheckTexts {
        &texts().column_check
    }

    pub fn show(mut self, ui: &mut Ui) -> Option<SuggestionMove> {
        let most = ui.ctx().content_rect().height() * Self::SHARE_OF_HEIGHT;
        let mut chosen = None;
        self.title(ui);
        ScrollArea::vertical()
            .id_salt(("suggestions", self.column))
            .max_height(most)
            .show(ui, |ui| {
                for rule in &self.prepared_by {
                    let done = texts().reading.operation(&rule.op);
                    let done = Self::says().added_to_reading.fill(&[&done]);
                    if Self::added(ui, &done) {
                        chosen = Some(SuggestionMove::RemoveRule(rule.clone()));
                    }
                }
                chosen = chosen.take().or(self.suggestions(ui));
            });
        chosen
    }

    fn title(&self, ui: &mut Ui) {
        let says = Self::says();
        let Some(inspection) = &self.inspection else {
            ui.label(RichText::new(says.suggestions_title).strong());
            ui.weak(says.reading_column);
            return;
        };
        let open = inspection
            .suggestions()
            .all()
            .iter()
            .filter(|suggestion| self.added_step(suggestion).is_none())
            .count();
        ui.horizontal(|ui| {
            let title = format!("{} ({open})", says.suggestions_title);
            ui.label(RichText::new(title).strong());
            ui.weak(match open {
                0 => says.nothing_found,
                _ => says.suggestions_note,
            });
        });
    }

    fn suggestions(&mut self, ui: &mut Ui) -> Option<SuggestionMove> {
        let suggestions = self.inspection.as_ref()?.suggestions();
        let shown = suggestions.shown().to_vec();
        let hidden = suggestions.hidden();
        let mut chosen = None;
        let mut looked_at = None;
        for (index, suggestion) in shown.into_iter().enumerate() {
            if let Some(step) = self.added_step(&suggestion) {
                let done = Self::says().action(suggestion.rule, self.column);
                let done = Self::says().added_to_values.fill(&[&done]);
                if Self::added(ui, &done) {
                    chosen = Some(SuggestionMove::RemoveStep(step));
                }
                continue;
            }
            Frame::group(ui.style()).show(ui, |ui| {
                ui.set_width(ui.available_width());
                Self::card_row(ui, |ui| {
                    let takes = ui
                        .button(Self::says().add)
                        .on_hover_text(Self::says().add_hint)
                        .clicked();
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        if Self::evidence(ui, &suggestion) {
                            looked_at = Some(index);
                        }
                        self.question(ui, &suggestion);
                    });
                    if takes {
                        chosen = Some(SuggestionMove::Take(Box::new(suggestion)));
                    }
                });
            });
        }
        if hidden > 0 {
            ui.weak(Self::says().weaker_suggestions.of(hidden));
        }
        if let (Some(index), Some(inspection)) = (looked_at, &mut self.inspection) {
            inspection.show_suggestion(index);
        }
        chosen
    }

    /// The step of the recipe the suggestion added, if it did.
    fn added_step(&self, suggestion: &Suggestion) -> Option<SuggestedStep> {
        let recipe = self.recipe.as_ref()?;
        match Self::says().suggested_action(suggestion, self.column) {
            SuggestedAction::AddStep(step) => step.added_to(recipe).is_some().then_some(step),
            SuggestedAction::Prepare(_) => None,
        }
    }

    /// Something added earlier, in the place its suggestion had; returns whether to undo it.
    fn added(ui: &mut Ui, done: &str) -> bool {
        Frame::group(ui.style())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                Self::card_row(ui, |ui| {
                    let undo = ui
                        .button(texts().undo)
                        .on_hover_text(Self::says().undo_added_hint)
                        .clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Mark::Done);
                        ui.label(done);
                    });
                    undo
                })
            })
            .inner
    }

    /// A card's one row, filled from its button on the right.
    fn card_row<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), content)
                .inner
        })
        .inner
    }

    /// What a click adds and to which step, asked as a question.
    fn question(&self, ui: &mut Ui, suggestion: &Suggestion) {
        let says = Self::says();
        let change = says.action(suggestion.rule, self.column);
        let question = match says.suggested_action(suggestion, self.column) {
            SuggestedAction::Prepare(_) => &says.add_to_reading,
            SuggestedAction::AddStep(_) => &says.add_to_values,
        };
        ui.label(question.fill(&[&change]));
    }

    /// What a suggestion found and its examples; returns whether its view was asked for.
    fn evidence(ui: &mut Ui, suggestion: &Suggestion) -> bool {
        let says = Self::says();
        let finding = says.finding(&suggestion.finding, &suggestion.rows, |count| {
            texts().number(count)
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(finding).strong());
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
            if suggestion.rule == Rule::ZeroAmounts {
                ui.weak(says.zero_amounts_detail);
            }
            let see = format!("{} {}", says.see, says.view(suggestion.rule.view()));
            ui.link(see).on_hover_text(says.see_hint).clicked()
        })
        .inner
    }
}
