use crate::language::texts;
use crate::widgets::VALUE_SEPARATOR;
use splitter_core::project::Project;
use splitter_core::{
    CsvSource, Problem, ReadingChange, ReadingSettings, Recipe, SourceProfile, Workspace,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

/// The readings confirmed in layer 1 for files outside a project, for as long as the window is
/// open: a project keeps them in its checklist instead.
pub struct SessionReadings;

impl SessionReadings {
    fn readings() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, ReadingSettings>> {
        static READINGS: Mutex<BTreeMap<PathBuf, ReadingSettings>> = Mutex::new(BTreeMap::new());
        READINGS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn key(path: &Path) -> PathBuf {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
    }

    pub fn keep(path: &Path, reading: ReadingSettings) {
        Self::readings().insert(Self::key(path), reading);
    }

    pub fn of(path: &Path) -> Option<ReadingSettings> {
        Self::readings().get(&Self::key(path)).cloned()
    }
}

/// The characters of a file that the accepted files of its folder did not have, looked for on
/// a thread of its own, since it reads the whole file.
pub struct NewCharacters {
    arriving: Option<Receiver<Vec<char>>>,
    found: Vec<char>,
}

impl NewCharacters {
    fn look_for(path: &Path, reading: &ReadingSettings) -> Self {
        let (sender, arriving) = channel();
        let (path, reading) = (path.to_path_buf(), reading.clone());
        thread::spawn(move || {
            let found = OpenedCsv::workspace_of(&path)
                .and_then(|workspace| {
                    let source = workspace.open_csv(&path, &reading)?;
                    workspace.new_characters(&path, &source)
                })
                .unwrap_or_default();
            sender.send(found).ok();
        });
        Self {
            arriving: Some(arriving),
            found: Vec::new(),
        }
    }

    fn none() -> Self {
        Self {
            arriving: None,
            found: Vec::new(),
        }
    }

    /// The new characters found so far: none until the look is done.
    pub fn found(&mut self) -> &[char] {
        if let Some(found) = self
            .arriving
            .as_ref()
            .and_then(|arriving| arriving.try_recv().ok())
        {
            self.found = found;
            self.arriving = None;
        }
        &self.found
    }

    pub fn is_looking(&self) -> bool {
        self.arriving.is_some()
    }
}

pub struct OpenedCsv {
    pub path: PathBuf,
    pub workspace: Workspace,
    pub source: CsvSource,
    pub profile: SourceProfile,
    /// The columns whose decisions a new reading undid, when the file was opened read anew.
    pub reading_change: ReadingChange,
    pub new_characters: NewCharacters,
}

impl OpenedCsv {
    const GOLD_EXTENSION: &'static str = "gold.csv";

    /// Opens the file as the project reads it, or outside a project as it was confirmed while
    /// the window is open, else with the default reading.
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let workspace = Self::workspace_of(path)?;
        let reading = Self::reading_in(&workspace, path)?;
        Self::open_in(workspace, path, &reading)
    }

    /// How the file is read: as the project keeps it, or as confirmed in this session.
    pub fn reading_in(workspace: &Workspace, path: &Path) -> anyhow::Result<ReadingSettings> {
        match SessionReadings::of(path) {
            Some(reading) if workspace.project().is_none() => Ok(reading),
            _ => Ok(workspace.reading_of(path)?),
        }
    }

    /// Opens the file read another way, from a fix on a problem's card, and keeps that reading
    /// in the project.
    pub fn open_changed(
        path: &Path,
        change: impl FnOnce(ReadingSettings) -> ReadingSettings,
    ) -> anyhow::Result<Self> {
        let workspace = Self::workspace_of(path)?;
        let reading = change(Self::reading_in(&workspace, path)?);
        let mut opened = Self::open_in(workspace, path, &reading)?;
        if opened.workspace.project().is_none() {
            SessionReadings::keep(path, reading);
        }
        opened.reading_change = opened.workspace.remember_reading(path, &opened.source)?;
        Ok(opened)
    }

    fn open_in(
        workspace: Workspace,
        path: &Path,
        reading: &ReadingSettings,
    ) -> anyhow::Result<Self> {
        let source = workspace.open_csv(path, reading)?;
        Self::of_source(workspace, path, source)
    }

    /// The file already read with the reading it is to be checked with.
    pub fn of_source(workspace: Workspace, path: &Path, source: CsvSource) -> anyhow::Result<Self> {
        let profile = source.profile()?;
        let new_characters = match workspace.project() {
            Some(_) => NewCharacters::look_for(path, source.reading()),
            None => NewCharacters::none(),
        };
        Ok(Self {
            path: path.to_path_buf(),
            workspace,
            source,
            profile,
            reading_change: ReadingChange::default(),
            new_characters,
        })
    }

    pub fn workspace_of(path: &Path) -> splitter_core::Result<Workspace> {
        Workspace::locate(&Self::directory_of(path))
    }

    /// The folder the file is in, also for a path given relative to where the window started.
    fn directory_of(path: &Path) -> PathBuf {
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        match absolute.parent() {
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
            (
                self.source.rows_with_extra_fields_left_out().rows,
                &texts().rows_with_extra_fields_left_out,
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
