use crate::app::{LaunchOptions, Transition};
use crate::graphics::{ShareRing, StepBadge};
use crate::messages;
use crate::review::{FinishedReview, Leave, ReviewScreen};
use crate::setup::{OpenedCsv, RecipeStatus, ReviewSetup};
use crate::tutorial::Practice;
use crate::widgets::{FileChoice, StatusLine, path_label};
use eframe::egui::{
    Align, Button, CentralPanel, ComboBox, Frame, Grid, Layout, RichText, ScrollArea, Ui,
};
use std::path::Path;

struct ColumnPreview {
    column: String,
    filled: f64,
    values: Vec<String>,
}

#[derive(Default)]
pub struct StartScreen {
    csv_path: String,
    setup: Option<ReviewSetup>,
    column_preview: Option<ColumnPreview>,
    status: StatusLine,
}

impl StartScreen {
    const FORM_SPACING: [f32; 2] = [16.0, 10.0];
    const SECTION_SPACING: f32 = 14.0;
    const CARD_WIDTH: f32 = 760.0;
    const CARD_MARGIN: f32 = 24.0;
    const CARD_TOP_MARGIN: f32 = 32.0;
    const LABEL_WIDTH: f32 = 130.0;
    const SAMPLE_VALUES_SHOWN: usize = 8;
    const LIST_WIDTH: f32 = 420.0;

    /// Opens what the command line names and starts the review right away when a column or a
    /// recipe was named too.
    pub fn launch(&mut self, options: &LaunchOptions) -> Option<ReviewScreen> {
        let csv = options.csv.as_ref()?;
        self.open(csv);
        let setup = self.setup.as_mut()?;
        if let Some(column) = &options.column {
            let known = setup.opened.source.column_index(column);
            self.status.report(known)?;
            setup.choose_column(column, None);
        }
        if let Some(recipe) = options.recipe_path(&setup.opened.workspace) {
            setup.choose_recipe(recipe);
        }
        options.names_the_review().then(|| self.start()).flatten()
    }

    pub fn show_message(&mut self, message: String) {
        self.status.info(message);
    }

    pub fn after(finished: FinishedReview, leave: Leave) -> Self {
        let mut screen = Self::default();
        if let Some(summary) = screen.status.report(finished.summary) {
            screen.status.info(summary);
        }
        let previous = finished.previous;
        match leave {
            Leave::EndPractice => screen.status.info(messages::PRACTICE_ENDED),
            Leave::OtherColumn => screen.adopt(finished.opened, Some(&previous.column)),
            Leave::OtherFile => match FileChoice::OpenCsv.pick(&finished.opened.path) {
                Some(path) => {
                    screen.open(&path);
                    if let Some(setup) = &mut screen.setup {
                        setup.follow(&previous);
                    }
                }
                None => screen.adopt(finished.opened, Some(&previous.column)),
            },
        }
        screen
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Transition> {
        let dropped = ui.input(|input| {
            input
                .raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf())
        });
        if let Some(path) = dropped {
            self.open(&path);
        }
        self.refresh_column_preview();
        CentralPanel::default()
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(Self::CARD_TOP_MARGIN);
                            Frame::group(ui.style())
                                .inner_margin(Self::CARD_MARGIN)
                                .show(ui, |ui| {
                                    ui.set_width(Self::CARD_WIDTH);
                                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                        self.contents(ui)
                                    })
                                    .inner
                                })
                                .inner
                        })
                        .inner
                    })
                    .inner
            })
            .inner
    }

    fn contents(&mut self, ui: &mut Ui) -> Option<Transition> {
        ui.heading(RichText::new(messages::APP_NAME).strong());
        ui.label(messages::TAGLINE);
        let practice = ui
            .horizontal(|ui| {
                ui.weak(messages::NEW_HERE);
                ui.link(messages::TRY_PRACTICE)
                    .on_hover_text(messages::TRY_PRACTICE_HINT)
                    .clicked()
            })
            .inner;
        if practice {
            let review = Practice::start();
            return self
                .status
                .report(review)
                .map(|review| Transition::StartReview(Box::new(review)));
        }
        ui.add_space(Self::FORM_SPACING[1]);
        self.status.show(ui);
        Self::step_heading(ui, 1, messages::CSV_STEP);
        self.form(ui, "csv_step", Self::file_rows);
        if self.setup.is_some() {
            Self::step_heading(ui, 2, messages::COLUMN_STEP);
            self.form(ui, "column_step", Self::column_rows);
            self.column_preview_section(ui);
            Self::step_heading(ui, 3, messages::RECIPE_STEP);
            self.form(ui, "recipe_step", |screen, ui| {
                screen.project_row(ui);
                screen.recipe_rows(ui);
            });
        } else {
            ui.weak(messages::DROP_HINT);
        }
        ui.add_space(Self::SECTION_SPACING);
        let ready = self.setup.as_ref().is_some_and(ReviewSetup::can_start);
        let start = Button::new(
            RichText::new(messages::START_REVIEW)
                .heading()
                .color(ui.visuals().selection.stroke.color),
        )
        .fill(ui.visuals().selection.bg_fill);
        let clicked = ui
            .add_enabled(ready, start)
            .on_disabled_hover_text(messages::START_NEEDS)
            .clicked();
        clicked
            .then(|| self.start())
            .flatten()
            .map(|review| Transition::StartReview(Box::new(review)))
    }

    fn step_heading(ui: &mut Ui, number: usize, title: &str) {
        ui.add_space(Self::SECTION_SPACING);
        ui.horizontal(|ui| {
            ui.add(StepBadge(number));
            ui.heading(title);
        });
    }

    fn form(&mut self, ui: &mut Ui, id: &str, rows: impl FnOnce(&mut Self, &mut Ui)) {
        Grid::new(id)
            .num_columns(2)
            .spacing(Self::FORM_SPACING)
            .min_col_width(Self::LABEL_WIDTH)
            .show(ui, |ui| rows(self, ui));
    }

    fn file_rows(&mut self, ui: &mut Ui) {
        ui.label(messages::CSV_FILE);
        if FileChoice::OpenCsv.field(ui, &mut self.csv_path) {
            let path = self.csv_path.trim().to_string();
            self.open(Path::new(&path));
        }
        ui.end_row();
        if let Some(setup) = &self.setup {
            ui.label("");
            ui.weak(setup.opened.describe());
            ui.end_row();
        }
    }

    fn column_rows(&mut self, ui: &mut Ui) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        ui.label(messages::COLUMN_TO_SPLIT);
        let mut chosen = setup.column().unwrap_or_default().to_string();
        let selected = if chosen.is_empty() {
            messages::CHOOSE_COLUMN.to_string()
        } else {
            chosen.clone()
        };
        let mut changed = false;
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("column")
                .selected_text(selected)
                .width(Self::LIST_WIDTH)
                .show_ui(ui, |ui| {
                    for column in &setup.columns {
                        changed |= ui
                            .selectable_value(&mut chosen, column.name.clone(), column.label())
                            .changed();
                    }
                });
            if setup.is_suggested(&chosen) {
                ui.weak(messages::SUGGESTED)
                    .on_hover_text(messages::SUGGESTED_HINT);
            }
        });
        if changed {
            setup.choose_column(&chosen, None);
        }
        ui.end_row();
    }

    fn column_preview_section(&self, ui: &mut Ui) {
        let Some(preview) = &self.column_preview else {
            return;
        };
        ui.add_space(Self::FORM_SPACING[1]);
        ui.horizontal(|ui| {
            ui.strong(format!("{} '{}'", messages::SAMPLE_VALUES, preview.column));
            ui.separator();
            ShareRing::labelled(ui, preview.filled, messages::FILLED);
        });
        for value in &preview.values {
            ui.monospace(value);
        }
    }

    fn project_row(&mut self, ui: &mut Ui) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        ui.label(messages::PROJECT);
        let mut created = None;
        match setup.opened.workspace.project() {
            Some(project) => {
                ui.label(&project.config().name)
                    .on_hover_text(project.root().display().to_string());
            }
            None => {
                let create = ui
                    .horizontal(|ui| {
                        ui.label(messages::NO_PROJECT)
                            .on_hover_text(messages::NO_PROJECT_HINT);
                        ui.button(messages::CREATE_PROJECT)
                            .on_hover_text(messages::CREATE_PROJECT_HINT)
                            .clicked()
                    })
                    .inner;
                let folder = create
                    .then(|| FileChoice::pick_folder(&setup.opened.directory()))
                    .flatten();
                created = folder.map(|folder| setup.opened.create_project(&folder));
            }
        }
        ui.end_row();
        if let Some(created) = created
            && self.status.report(created).is_some()
        {
            self.reread_setup();
        }
    }

    fn recipe_rows(&mut self, ui: &mut Ui) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        if setup.column().is_none() {
            return;
        }
        ui.label(messages::RECIPE);
        let mut index = setup.recipe_index();
        let mut picked = None;
        ui.horizontal(|ui| {
            let selected = setup
                .recipe()
                .map(|check| check.label())
                .unwrap_or_default();
            ComboBox::from_id_salt("recipe")
                .selected_text(selected)
                .width(Self::LIST_WIDTH)
                .show_ui(ui, |ui| {
                    for (option, check) in setup.recipes().iter().enumerate() {
                        ui.selectable_value(&mut index, option, check.label())
                            .on_hover_text(check.path.display().to_string());
                    }
                });
            let directory = setup.opened.workspace.recipes_dir();
            if ui
                .button(messages::OPEN_RECIPE)
                .on_hover_text(messages::OPEN_RECIPE_HINT)
                .clicked()
            {
                picked = FileChoice::OpenRecipe.pick(&directory);
            }
            if ui
                .button(messages::NEW_RECIPE_AS)
                .on_hover_text(messages::NEW_RECIPE_AS_HINT)
                .clicked()
            {
                picked = FileChoice::SaveRecipe.pick(&directory);
            }
        });
        setup.choose_recipe_option(index);
        if let Some(path) = picked {
            setup.choose_recipe(path);
        }
        ui.end_row();
        let Some(check) = setup.recipe() else {
            return;
        };
        ui.label("");
        ui.horizontal(|ui| {
            match &check.status {
                RecipeStatus::New => ui.label(messages::NEW_RECIPE),
                RecipeStatus::Existing(recipe) => ui.label(format!(
                    "{} {} {}",
                    messages::RESUMES_RECIPE,
                    recipe.steps.len(),
                    messages::STEPS
                )),
                RecipeStatus::Unreadable(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error)
                }
            };
            path_label(ui, &check.path);
        });
        ui.end_row();
        if matches!(check.status, RecipeStatus::New) {
            self.key_column_row(ui);
        }
    }

    fn key_column_row(&mut self, ui: &mut Ui) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        ui.label(messages::KEY_COLUMN)
            .on_hover_text(messages::KEY_COLUMN_HINT);
        let selected = setup
            .key_column
            .clone()
            .unwrap_or(messages::NO_KEY_COLUMN.to_string());
        ComboBox::from_id_salt("key_column")
            .selected_text(selected)
            .width(Self::LIST_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut setup.key_column, None, messages::NO_KEY_COLUMN);
                for header in setup.opened.source.headers() {
                    ui.selectable_value(&mut setup.key_column, Some(header.clone()), header);
                }
            });
        ui.end_row();
    }

    fn open(&mut self, path: &Path) {
        self.csv_path = path.display().to_string();
        match OpenedCsv::open(path) {
            Ok(opened) => {
                self.status.clear();
                self.adopt(opened, None);
            }
            Err(error) => {
                self.setup = None;
                self.status.error(error);
            }
        }
    }

    fn adopt(&mut self, opened: OpenedCsv, just_reviewed: Option<&str>) {
        self.csv_path = opened.path.display().to_string();
        self.column_preview = None;
        self.setup = self.status.report(ReviewSetup::new(opened));
        if let Some(setup) = &mut self.setup {
            setup.suggest_column(just_reviewed);
        }
    }

    fn reread_setup(&mut self) {
        let Some(setup) = self.setup.take() else {
            return;
        };
        let column = setup.column().map(str::to_string);
        self.setup = self.status.report(ReviewSetup::new(setup.opened));
        if let (Some(setup), Some(column)) = (&mut self.setup, column) {
            setup.choose_column(&column, None);
        }
    }

    fn refresh_column_preview(&mut self) {
        let Some(setup) = &self.setup else {
            self.column_preview = None;
            return;
        };
        let Some(column) = setup.column() else {
            self.column_preview = None;
            return;
        };
        let current = self.column_preview.as_ref().map(|preview| &preview.column);
        if current.is_some_and(|current| current == column) {
            return;
        }
        let values = setup
            .opened
            .sample_values(column, Self::SAMPLE_VALUES_SHOWN);
        let filled = setup.opened.filled_share(column);
        let column = column.to_string();
        self.column_preview = self.status.report(values).map(|values| ColumnPreview {
            column,
            filled,
            values,
        });
    }

    fn start(&mut self) -> Option<ReviewScreen> {
        let started = self.setup.as_ref()?.start_session();
        let (session, recipe_path) = self.status.report(started)?;
        let setup = self.setup.take()?;
        Some(ReviewScreen::new(session, setup.opened, recipe_path))
    }
}
