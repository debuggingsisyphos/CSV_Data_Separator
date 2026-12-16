use crate::language::texts;
use crate::widgets::VALUE_SEPARATOR;
use splitter_core::project::Project;
use splitter_core::{
    ColumnSample, CsvSource, DialectOverrides, Problem, Recipe, SourceProfile, Workspace,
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
        Self::open_as(path, DialectOverrides::default())
    }

    pub fn open_as(path: &Path, overrides: DialectOverrides) -> anyhow::Result<Self> {
        let directory = Self::directory_of(path);
        let workspace = Workspace::locate(&directory);
        let source = workspace.open_csv(path, overrides)?;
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
            format!("{} \"{}\"", texts().delimiter, dialect.delimiter_label()),
            texts().rows.of(self.profile.rows),
        ]
        .join(VALUE_SEPARATOR)
    }
}

pub enum RecipeStatus {
    New,
    Existing(Box<Recipe>),
    Unreadable(Problem),
}

pub struct RecipeCheck {
    pub path: PathBuf,
    pub status: RecipeStatus,
}

impl RecipeCheck {
    pub fn of(path: PathBuf) -> Self {
        let status = if !path.exists() {
            RecipeStatus::New
        } else {
            match Recipe::load(&path) {
                Ok(recipe) => RecipeStatus::Existing(Box::new(recipe)),
                Err(error) => RecipeStatus::Unreadable(error.problem()),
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
            RecipeStatus::New => texts().new.to_string(),
            RecipeStatus::Existing(recipe) => texts().steps.of(recipe.steps.len()),
            RecipeStatus::Unreadable(_) => texts().unreadable.to_string(),
        };
        format!("{}{VALUE_SEPARATOR}{state}", self.name())
    }
}
