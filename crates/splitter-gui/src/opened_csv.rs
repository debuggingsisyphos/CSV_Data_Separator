use crate::language::texts;
use crate::widgets::VALUE_SEPARATOR;
use splitter_core::project::Project;
use splitter_core::{
    CsvSource, Problem, ReadingChange, ReadingSettings, Recipe, SourceProfile, Workspace,
};
use std::path::{Path, PathBuf};

pub struct OpenedCsv {
    pub path: PathBuf,
    pub workspace: Workspace,
    pub source: CsvSource,
    pub profile: SourceProfile,
    /// The columns whose decisions a new reading undid, when the file was opened read anew.
    pub reading_change: ReadingChange,
}

impl OpenedCsv {
    const GOLD_EXTENSION: &'static str = "gold.csv";

    /// Opens the file as the project reads it, or with the default reading outside a project.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let workspace = Self::workspace_of(path);
        let reading = workspace.reading_of(path)?;
        Self::open_in(workspace, path, &reading)
    }

    /// Opens the file read another way, from a fix on a problem's card, and keeps that reading
    /// in the project.
    pub fn open_changed(
        path: &Path,
        change: impl FnOnce(ReadingSettings) -> ReadingSettings,
    ) -> anyhow::Result<Self> {
        let workspace = Self::workspace_of(path);
        let reading = change(workspace.reading_of(path)?);
        let mut opened = Self::open_in(workspace, path, &reading)?;
        opened.reading_change = opened.workspace.remember_reading(path, &opened.source)?;
        Ok(opened)
    }

    fn open_in(
        workspace: Workspace,
        path: &Path,
        reading: &ReadingSettings,
    ) -> anyhow::Result<Self> {
        let source = workspace.open_csv(path, reading)?;
        let profile = source.profile()?;
        Ok(Self {
            path: path.to_path_buf(),
            workspace,
            source,
            profile,
            reading_change: ReadingChange::default(),
        })
    }

    fn workspace_of(path: &Path) -> Workspace {
        Workspace::locate(&Self::directory_of(path))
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

    pub fn create_project(&mut self, folder: &Path) -> anyhow::Result<()> {
        self.workspace = Workspace::of_project(Project::init(folder)?);
        Ok(())
    }

    pub fn describe(&self) -> String {
        let dialect = self.source.dialect();
        let mut parts = vec![
            dialect.encoding.label().to_string(),
            format!("{} \"{}\"", texts().delimiter, dialect.delimiter_label()),
            texts().rows.of(self.profile.rows),
        ];
        let left_out = [
            (self.source.rows_above_header(), &texts().rows_above_header),
            (
                self.source.empty_rows_left_out(),
                &texts().empty_rows_left_out,
            ),
            (self.source.left_out_columns(), &texts().left_out_columns),
            (
                self.source.reading().prepare.len(),
                &texts().preparation_rules,
            ),
        ];
        for (count, noun) in left_out {
            if count > 0 {
                parts.push(noun.of(count));
            }
        }
        parts.join(VALUE_SEPARATOR)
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
