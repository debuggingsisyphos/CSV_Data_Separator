use crate::file_checks::FileChecks;
use crate::file_dialog::FileChoice;
use crate::language::texts;
use crate::notices::StatusLine;
use crate::opened_csv::RecipeStatus;
use crate::widgets::path_label;
use eframe::egui::{ComboBox, Grid, Ui};

/// Which recipe the selected column is split with: its own, one made for the same column of
/// another file, or a new one.
pub struct RecipeChoice<'a> {
    pub checks: &'a mut FileChecks,
    pub status: &'a mut StatusLine,
}

impl RecipeChoice<'_> {
    const LIST_WIDTH: f32 = 360.0;
    const FORM_SPACING: [f32; 2] = [16.0, 10.0];

    pub fn show(&mut self, ui: &mut Ui) {
        let mut index = self.checks.recipe_index();
        let mut picked = None;
        Grid::new("recipe_choice")
            .num_columns(2)
            .spacing(Self::FORM_SPACING)
            .show(ui, |ui| {
                ui.label(texts().recipe);
                ui.horizontal(|ui| {
                    self.known_recipes(ui, &mut index);
                    let directory = self.checks.opened.workspace.recipes_dir();
                    let opened = FileChoice::OpenRecipe
                        .button(texts().open_recipe)
                        .hint(texts().open_recipe_hint)
                        .show(ui, &directory);
                    let created = FileChoice::SaveRecipe
                        .button(texts().new_recipe_as)
                        .hint(texts().new_recipe_as_hint)
                        .show(ui, &directory);
                    picked = opened.or(created);
                });
                ui.end_row();
                self.state(ui);
            });
        self.checks.choose_recipe_option(index);
        if let Some(path) = picked.and_then(|picked| self.status.report(picked)) {
            self.checks.choose_recipe(path);
        }
    }

    fn known_recipes(&self, ui: &mut Ui, index: &mut usize) {
        let selected = self
            .checks
            .recipe()
            .map(|check| check.label())
            .unwrap_or_default();
        ComboBox::from_id_salt("recipe")
            .selected_text(selected)
            .width(Self::LIST_WIDTH)
            .show_ui(ui, |ui| {
                for (option, check) in self.checks.recipes().iter().enumerate() {
                    ui.selectable_value(index, option, check.label())
                        .on_hover_text(check.path.display().to_string());
                }
            });
    }

    fn state(&self, ui: &mut Ui) {
        let Some(check) = self.checks.recipe() else {
            return;
        };
        ui.label("");
        ui.horizontal(|ui| {
            match &check.status {
                RecipeStatus::New => ui.label(texts().new_recipe),
                RecipeStatus::Existing(recipe) => ui.label(format!(
                    "{} {}",
                    texts().resumes_recipe,
                    texts().steps.of(recipe.steps.len())
                )),
                RecipeStatus::Unreadable(problem) => ui.colored_label(
                    ui.visuals().error_fg_color,
                    texts().problems.describe(problem),
                ),
            };
            path_label(ui, &check.path);
        });
        ui.end_row();
    }
}
