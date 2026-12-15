use crate::app::Transition;
use crate::graphics::{ShareRing, StepBadge};
use crate::messages;
use crate::review::{FinishedReview, ReviewScreen};
use crate::widgets::{FileChoice, StatusLine, VALUE_SEPARATOR, path_label, percent};
use eframe::egui::{
    Align, Button, CentralPanel, ComboBox, Frame, Grid, Layout, RichText, ScrollArea, TextEdit, Ui,
};
use splitter_core::project::Project;
use splitter_core::{
    ColumnSample, CsvSource, DialectOverrides, InputSettings, Recipe, SourceProfile, Workspace,
};
use std::path::{Path, PathBuf};

pub struct OpenedCsv {
    pub path: PathBuf,
    pub workspace: Workspace,
    pub source: CsvSource,
    pub profile: SourceProfile,
}

impl OpenedCsv {
    const RECIPE_EXTENSION: &'static str = "toml";
    const GOLD_EXTENSION: &'static str = "gold.csv";

    fn open(path: &Path) -> anyhow::Result<Self> {
        let directory = Self::directory_of(path);
        let workspace = Workspace::locate(&directory);
        let source = workspace.open_csv(path, DialectOverrides::default())?;
        let profile = source.profile()?;
        Ok(Self {
            path: path.to_path_buf(),
            workspace,
            source,
            profile,
        })
    }

    fn directory_of(path: &Path) -> PathBuf {
        match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        }
    }

    pub fn directory(&self) -> PathBuf {
        Self::directory_of(&self.path)
    }

    pub fn file_stem(&self) -> String {
        self.path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn default_recipe_file(&self) -> PathBuf {
        self.path.with_extension(Self::RECIPE_EXTENSION)
    }

    pub fn gold_file(&self) -> Option<PathBuf> {
        Some(self.path.with_extension(Self::GOLD_EXTENSION)).filter(|path| path.is_file())
    }

    fn sample_values(&self, column: &str, count: usize) -> anyhow::Result<Vec<String>> {
        let values = self.source.column_values(column)?;
        Ok(ColumnSample::evenly_spaced(column, values, count)
            .cells()
            .to_vec())
    }

    fn filled_share(&self, column: &str) -> f64 {
        self.profile
            .columns
            .iter()
            .find(|profile| profile.name == column)
            .map(|profile| self.profile.filled_share(profile))
            .unwrap_or_default()
    }

    fn create_project(&mut self, folder: &Path) -> anyhow::Result<()> {
        self.workspace = Workspace::of_project(Project::init(folder)?);
        Ok(())
    }

    fn describe(&self) -> String {
        let dialect = self.source.dialect();
        [
            dialect.encoding.label().to_string(),
            format!("{} \"{}\"", messages::DELIMITER, dialect.delimiter_label()),
            format!("{} {}", self.profile.rows, messages::ROWS),
        ]
        .join(VALUE_SEPARATOR)
    }
}

enum RecipeStatus {
    New,
    Existing(Box<Recipe>),
    Unreadable(String),
}

struct RecipeCheck {
    path: PathBuf,
    status: RecipeStatus,
}

impl RecipeCheck {
    fn of(path: PathBuf) -> Self {
        let status = if !path.exists() {
            RecipeStatus::New
        } else {
            match Recipe::load(&path) {
                Ok(recipe) => RecipeStatus::Existing(Box::new(recipe)),
                Err(error) => RecipeStatus::Unreadable(error.to_string()),
            }
        };
        Self { path, status }
    }

    fn existing(&self) -> Option<&Recipe> {
        match &self.status {
            RecipeStatus::Existing(recipe) => Some(recipe),
            _ => None,
        }
    }
}

struct ColumnPreview {
    column: String,
    filled: f64,
    values: Vec<String>,
}

#[derive(Default)]
pub struct StartScreen {
    csv_path: String,
    opened: Option<OpenedCsv>,
    column: String,
    key_column: Option<String>,
    recipe_name: String,
    recipe_file: String,
    recipe_check: Option<RecipeCheck>,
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
    const NAME_FIELD_WIDTH: f32 = 240.0;
    const COLUMN_LIST_WIDTH: f32 = 360.0;

    pub fn opening(path: PathBuf) -> Self {
        let mut screen = Self {
            csv_path: path.display().to_string(),
            ..Self::default()
        };
        screen.open_csv();
        screen
    }

    pub fn after(finished: FinishedReview) -> Self {
        let mut screen = Self::default();
        screen.adopt(finished.opened);
        if let Some(summary) = screen.status.report(finished.summary) {
            screen.status.info(summary);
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
            self.csv_path = path.display().to_string();
            self.open_csv();
        }
        self.refresh_recipe_check();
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
        ui.add_space(Self::FORM_SPACING[1]);
        self.status.show(ui);
        Self::step_heading(ui, 1, messages::CSV_STEP);
        self.form(ui, "csv_step", Self::file_rows);
        if self.opened.is_some() {
            Self::step_heading(ui, 2, messages::RECIPE_STEP);
            self.form(ui, "recipe_step", |screen, ui| {
                screen.project_row(ui);
                screen.recipe_rows(ui);
            });
            Self::step_heading(ui, 3, messages::COLUMN_STEP);
            self.form(ui, "column_step", Self::column_rows);
            self.column_preview_section(ui);
        } else {
            ui.weak(messages::DROP_HINT);
        }
        ui.add_space(Self::SECTION_SPACING);
        let ready = self.can_start();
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
            self.open_csv();
        }
        ui.end_row();
        if let Some(opened) = &self.opened {
            ui.label("");
            ui.weak(opened.describe());
            ui.end_row();
        }
    }

    fn project_row(&mut self, ui: &mut Ui) {
        let Some(opened) = &mut self.opened else {
            return;
        };
        ui.label(messages::PROJECT);
        match opened.workspace.project() {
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
                    .then(|| FileChoice::pick_folder(&opened.directory()))
                    .flatten();
                if let Some(folder) = folder {
                    let created = opened.create_project(&folder);
                    self.status.report(created);
                }
            }
        }
        ui.end_row();
    }

    fn recipe_rows(&mut self, ui: &mut Ui) {
        let in_project = self
            .opened
            .as_ref()
            .is_some_and(|opened| opened.workspace.project().is_some());
        ui.label(messages::RECIPE);
        if in_project {
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.recipe_name)
                        .desired_width(Self::NAME_FIELD_WIDTH),
                );
                if let Some(check) = &self.recipe_check {
                    path_label(ui, &check.path);
                }
            });
        } else {
            FileChoice::SaveRecipe.field(ui, &mut self.recipe_file);
        }
        ui.end_row();
        let Some(check) = &self.recipe_check else {
            return;
        };
        ui.label("");
        match &check.status {
            RecipeStatus::New => ui.label(messages::NEW_RECIPE),
            RecipeStatus::Existing(recipe) => ui.label(format!(
                "{} {} {}, {} '{}'",
                messages::RESUMES_RECIPE,
                recipe.steps.len(),
                messages::STEPS,
                messages::LOWERCASE_COLUMN,
                recipe.input.column
            )),
            RecipeStatus::Unreadable(error) => ui.colored_label(ui.visuals().error_fg_color, error),
        };
        ui.end_row();
    }

    fn column_rows(&mut self, ui: &mut Ui) {
        let Some(opened) = &self.opened else {
            return;
        };
        if let Some(recipe) = self.recipe_check.as_ref().and_then(RecipeCheck::existing) {
            ui.label(messages::COLUMN_TO_SPLIT);
            ui.label(format!(
                "'{}' {}",
                recipe.input.column,
                messages::FROM_RECIPE
            ));
            ui.end_row();
            return;
        }
        ui.label(messages::COLUMN_TO_SPLIT);
        let selected = if self.column.is_empty() {
            messages::CHOOSE_COLUMN
        } else {
            &self.column
        };
        ComboBox::from_id_salt("column")
            .selected_text(selected)
            .width(Self::COLUMN_LIST_WIDTH)
            .show_ui(ui, |ui| {
                for column in &opened.profile.columns {
                    let filled = percent(opened.profile.filled_share(column));
                    let label = format!("{}   ({filled} {})", column.name, messages::FILLED);
                    ui.selectable_value(&mut self.column, column.name.clone(), label);
                }
            });
        ui.end_row();
        ui.label(messages::KEY_COLUMN)
            .on_hover_text(messages::KEY_COLUMN_HINT);
        let selected = self
            .key_column
            .as_deref()
            .unwrap_or(messages::NO_KEY_COLUMN);
        ComboBox::from_id_salt("key_column")
            .selected_text(selected)
            .width(Self::COLUMN_LIST_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.key_column, None, messages::NO_KEY_COLUMN);
                for header in opened.source.headers() {
                    ui.selectable_value(&mut self.key_column, Some(header.clone()), header);
                }
            });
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

    fn open_csv(&mut self) {
        match OpenedCsv::open(Path::new(self.csv_path.trim())) {
            Ok(opened) => {
                self.status.clear();
                self.adopt(opened);
            }
            Err(error) => {
                self.opened = None;
                self.status.error(error);
            }
        }
    }

    fn adopt(&mut self, opened: OpenedCsv) {
        self.csv_path = opened.path.display().to_string();
        self.recipe_name = opened.file_stem();
        self.recipe_file = opened.default_recipe_file().display().to_string();
        self.column.clear();
        self.key_column = None;
        self.recipe_check = None;
        self.column_preview = None;
        self.opened = Some(opened);
    }

    fn recipe_path(&self) -> Option<PathBuf> {
        let opened = self.opened.as_ref()?;
        match opened.workspace.project() {
            Some(project) => Some(self.recipe_name.trim())
                .filter(|name| !name.is_empty())
                .map(|name| project.recipe_path(name)),
            None => Some(self.recipe_file.trim())
                .filter(|file| !file.is_empty())
                .map(PathBuf::from),
        }
    }

    fn refresh_recipe_check(&mut self) {
        let path = self.recipe_path();
        let current = self.recipe_check.as_ref().map(|check| &check.path);
        if current != path.as_ref() {
            self.recipe_check = path.map(RecipeCheck::of);
        }
    }

    fn refresh_column_preview(&mut self) {
        let column = match self.recipe_check.as_ref().and_then(RecipeCheck::existing) {
            Some(recipe) => recipe.input.column.clone(),
            None => self.column.clone(),
        };
        let current = self.column_preview.as_ref().map(|preview| &preview.column);
        if column.is_empty() || current == Some(&column) {
            return;
        }
        let Some(opened) = &self.opened else {
            return;
        };
        let values = opened.sample_values(&column, Self::SAMPLE_VALUES_SHOWN);
        let filled = opened.filled_share(&column);
        self.column_preview = self.status.report(values).map(|values| ColumnPreview {
            column,
            filled,
            values,
        });
    }

    fn can_start(&self) -> bool {
        match self.recipe_check.as_ref().map(|check| &check.status) {
            Some(RecipeStatus::Existing(_)) => true,
            Some(RecipeStatus::New) => !self.column.is_empty(),
            Some(RecipeStatus::Unreadable(_)) | None => false,
        }
    }

    fn recipe_to_review(&self, path: &Path) -> anyhow::Result<Recipe> {
        if let Some(recipe) = self.recipe_check.as_ref().and_then(RecipeCheck::existing) {
            return Ok(recipe.clone());
        }
        let opened = self
            .opened
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!(messages::NO_CSV))?;
        opened.source.column_index(&self.column)?;
        let input = InputSettings::new(
            &self.column,
            self.key_column.clone(),
            opened.source.dialect(),
        );
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Recipe::new(&name, input))
    }

    fn start(&mut self) -> Option<ReviewScreen> {
        let recipe_path = self.recipe_path()?;
        let recipe = self.recipe_to_review(&recipe_path);
        let recipe = self.status.report(recipe)?;
        let opened = self.opened.as_ref()?;
        let session = opened.workspace.start_review(&opened.source, recipe);
        let session = self.status.report(session)?;
        let opened = self.opened.take()?;
        Some(ReviewScreen::new(session, opened, recipe_path))
    }
}
