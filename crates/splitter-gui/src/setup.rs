use crate::messages;
use crate::widgets::{VALUE_SEPARATOR, percent};
use anyhow::Context as _;
use splitter_core::project::Project;
use splitter_core::{
    ColumnProgress, ColumnSample, CsvSource, DialectOverrides, InputSettings, Recipe, RecipeShelf,
    ReviewSession, SourceProfile, Workspace,
};
use std::path::{Path, PathBuf};

pub struct OpenedCsv {
    pub path: PathBuf,
    pub workspace: Workspace,
    pub source: CsvSource,
    pub profile: SourceProfile,
}

impl OpenedCsv {
    const GOLD_EXTENSION: &'static str = "gold.csv";

    pub fn open(path: &Path) -> anyhow::Result<Self> {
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

    pub fn gold_file(&self) -> Option<PathBuf> {
        Some(self.path.with_extension(Self::GOLD_EXTENSION)).filter(|path| path.is_file())
    }

    pub fn sample_values(&self, column: &str, count: usize) -> anyhow::Result<Vec<String>> {
        let values = self.source.column_values(column)?;
        Ok(ColumnSample::evenly_spaced(column, values, count)
            .cells()
            .to_vec())
    }

    pub fn filled_share(&self, column: &str) -> f64 {
        self.profile
            .columns
            .iter()
            .find(|profile| profile.name == column)
            .map(|profile| self.profile.filled_share(profile))
            .unwrap_or_default()
    }

    pub fn create_project(&mut self, folder: &Path) -> anyhow::Result<()> {
        self.workspace = Workspace::of_project(Project::init(folder)?);
        Ok(())
    }

    pub fn describe(&self) -> String {
        let dialect = self.source.dialect();
        [
            dialect.encoding.label().to_string(),
            format!("{} \"{}\"", messages::DELIMITER, dialect.delimiter_label()),
            format!("{} {}", self.profile.rows, messages::ROWS),
        ]
        .join(VALUE_SEPARATOR)
    }
}

pub enum RecipeStatus {
    New,
    Existing(Box<Recipe>),
    Unreadable(String),
}

pub struct RecipeCheck {
    pub path: PathBuf,
    pub status: RecipeStatus,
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

    pub fn existing(&self) -> Option<&Recipe> {
        match &self.status {
            RecipeStatus::Existing(recipe) => Some(recipe),
            _ => None,
        }
    }

    pub fn name(&self) -> String {
        self.path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn label(&self) -> String {
        let state = match &self.status {
            RecipeStatus::New => messages::NEW.to_string(),
            RecipeStatus::Existing(recipe) => format!("{} {}", recipe.steps.len(), messages::STEPS),
            RecipeStatus::Unreadable(_) => messages::UNREADABLE.to_string(),
        };
        format!("{}{VALUE_SEPARATOR}{state}", self.name())
    }
}

/// A column of the opened file as offered on the start card.
pub struct ColumnChoice {
    pub name: String,
    pub filled: f64,
    pub to_split: bool,
    pub progress: ColumnProgress,
}

impl ColumnChoice {
    pub fn label(&self) -> String {
        let mut notes = vec![format!("{} {}", percent(self.filled), messages::FILLED)];
        if self.to_split {
            notes.push(messages::TEXT_TO_SPLIT.to_string());
        }
        match self.progress {
            ColumnProgress::Open => {}
            ColumnProgress::Started => notes.push(messages::RECIPE_STARTED.to_string()),
            ColumnProgress::Finished => notes.push(messages::RECIPE_FINISHED.to_string()),
        }
        format!("{}   ({})", self.name, notes.join(VALUE_SEPARATOR))
    }
}

/// The review that has just ended, so that the next one can follow on from it.
pub struct PreviousReview {
    pub column: String,
    pub recipe_path: PathBuf,
}

/// What a review starts from: the file, the column to split and the recipe for it.
pub struct ReviewSetup {
    pub opened: OpenedCsv,
    pub columns: Vec<ColumnChoice>,
    pub key_column: Option<String>,
    shelf: RecipeShelf,
    columns_to_split: Vec<String>,
    column: Option<String>,
    recipes: Vec<RecipeCheck>,
    recipe: usize,
}

impl ReviewSetup {
    pub fn new(opened: OpenedCsv) -> anyhow::Result<Self> {
        let workspace = &opened.workspace;
        let columns_to_split = workspace.columns_to_split(&opened.source)?;
        let columns = opened
            .profile
            .columns
            .iter()
            .map(|column| ColumnChoice {
                name: column.name.clone(),
                filled: opened.profile.filled_share(column),
                to_split: columns_to_split.contains(&column.name),
                progress: workspace.column_progress(&opened.source, &column.name),
            })
            .collect();
        Ok(Self {
            shelf: workspace.recipe_shelf(),
            columns,
            columns_to_split,
            key_column: None,
            column: None,
            recipes: Vec::new(),
            recipe: 0,
            opened,
        })
    }

    pub fn column(&self) -> Option<&str> {
        self.column.as_deref()
    }

    pub fn recipes(&self) -> &[RecipeCheck] {
        &self.recipes
    }

    pub fn recipe(&self) -> Option<&RecipeCheck> {
        self.recipes.get(self.recipe)
    }

    pub fn recipe_index(&self) -> usize {
        self.recipe
    }

    pub fn is_suggested(&self, column: &str) -> bool {
        self.columns_to_split
            .first()
            .is_some_and(|first| first == column)
    }

    /// Picks the column most worth splitting, other than the one just reviewed in this file.
    pub fn suggest_column(&mut self, just_reviewed: Option<&str>) {
        let suggestion = self
            .columns_to_split
            .iter()
            .find(|column| Some(column.as_str()) != just_reviewed)
            .cloned();
        if let Some(column) = suggestion {
            self.choose_column(&column, None);
        }
    }

    /// Continues in another file with the column and recipe of the previous review, if it fits.
    pub fn follow(&mut self, previous: &PreviousReview) {
        if self.opened.source.column_index(&previous.column).is_ok() {
            self.choose_column(&previous.column, Some(&previous.recipe_path));
        } else {
            self.suggest_column(None);
        }
    }

    /// The file's own recipe for the column is preferred, then the preferred one, then a new one.
    pub fn choose_column(&mut self, column: &str, preferred_recipe: Option<&Path>) {
        let own = RecipeCheck::of(
            self.opened
                .workspace
                .own_recipe_path(&self.opened.source, column),
        );
        let own_exists = own.existing().is_some();
        let mut recipes = vec![own];
        for stored in self.shelf.for_column(column) {
            if recipes.iter().all(|check| check.path != stored.path) {
                recipes.push(RecipeCheck {
                    path: stored.path.clone(),
                    status: RecipeStatus::Existing(Box::new(stored.recipe.clone())),
                });
            }
        }
        self.column = Some(column.to_string());
        self.recipes = recipes;
        self.recipe = 0;
        if let Some(preferred) = preferred_recipe.filter(|_| !own_exists) {
            self.choose_recipe(preferred.to_path_buf());
        }
    }

    pub fn choose_recipe_option(&mut self, index: usize) {
        if index < self.recipes.len() {
            self.recipe = index;
        }
    }

    /// An existing recipe brings its own column along.
    pub fn choose_recipe(&mut self, path: PathBuf) {
        let check = RecipeCheck::of(path);
        if let Some(recipe) = check.existing()
            && self.column.as_deref() != Some(recipe.input.column.as_str())
        {
            let column = recipe.input.column.clone();
            self.choose_column(&column, None);
        }
        self.recipe = match self
            .recipes
            .iter()
            .position(|known| known.path == check.path)
        {
            Some(index) => index,
            None => {
                self.recipes.push(check);
                self.recipes.len() - 1
            }
        };
    }

    pub fn can_start(&self) -> bool {
        self.column.is_some()
            && self.recipe().is_some_and(|check| {
                matches!(check.status, RecipeStatus::New | RecipeStatus::Existing(_))
            })
    }

    pub fn start_session(&self) -> anyhow::Result<(ReviewSession, PathBuf)> {
        let column = self.column.as_deref().context(messages::CHOOSE_COLUMN)?;
        let check = self.recipe().context(messages::CHOOSE_RECIPE)?;
        let recipe = match &check.status {
            RecipeStatus::Existing(recipe) => recipe.as_ref().clone(),
            RecipeStatus::New => {
                self.opened.source.column_index(column)?;
                let input = InputSettings::new(
                    column,
                    self.key_column.clone(),
                    self.opened.source.dialect(),
                );
                Recipe::new(&check.name(), input)
            }
            RecipeStatus::Unreadable(error) => anyhow::bail!("{error}"),
        };
        let session = self
            .opened
            .workspace
            .start_review(&self.opened.source, recipe)?;
        Ok((session, check.path.clone()))
    }
}
