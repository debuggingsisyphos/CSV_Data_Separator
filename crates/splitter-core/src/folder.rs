use crate::checklist::{AcceptedFile, FileChecklist};
use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use crate::workspace::Workspace;
use std::path::{Path, PathBuf};

/// Where a file of a folder stands in the person's pass through it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    New,
    InProgress,
    Accepted,
    Changed,
}

impl FileState {
    pub fn is_open(self) -> bool {
        self != Self::Accepted
    }
}

#[derive(Debug, Clone)]
pub struct FolderFile {
    pub path: PathBuf,
    pub key: String,
    pub state: FileState,
    pub checked: Option<FileChecklist>,
}

impl FolderFile {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// What a finished folder pass amounts to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FolderSummary {
    pub files: usize,
    pub columns_kept: usize,
    pub columns_split: usize,
    pub rows_written: usize,
}

/// The CSV files directly in a folder, each with its state from the project's checklist. Only
/// accepted files are read, to see whether they changed since.
#[derive(Debug, Clone)]
pub struct CsvFolder {
    pub directory: PathBuf,
    pub files: Vec<FolderFile>,
}

impl CsvFolder {
    const CSV_EXTENSION: &'static str = "csv";
    const GOLD_SUFFIX: &'static str = ".gold.csv";

    pub fn read(workspace: &Workspace, directory: &Path) -> Result<Self> {
        let checklist = workspace.checklist()?;
        let mut files = Vec::new();
        for path in Self::csv_files(directory)? {
            let key = workspace.project_path(&path);
            let checked = checklist.file(&key).cloned();
            let state = Self::state_of(&path, checked.as_ref())?;
            files.push(FolderFile {
                path,
                key,
                state,
                checked,
            });
        }
        Ok(Self {
            directory: directory.to_path_buf(),
            files,
        })
    }

    pub fn reread(&self, workspace: &Workspace) -> Result<Self> {
        Self::read(workspace, &self.directory)
    }

    fn csv_files(directory: &Path) -> Result<Vec<PathBuf>> {
        let entries =
            std::fs::read_dir(directory).map_err(|error| SplitterError::io(directory, error))?;
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.is_file() && Self::is_data_file(path))
            .collect();
        paths.sort();
        Ok(paths)
    }

    fn is_data_file(path: &Path) -> bool {
        let is_csv = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(Self::CSV_EXTENSION));
        let name = path.to_string_lossy().to_lowercase();
        is_csv && !name.ends_with(Self::GOLD_SUFFIX)
    }

    fn state_of(path: &Path, checked: Option<&FileChecklist>) -> Result<FileState> {
        let Some(checked) = checked else {
            return Ok(FileState::New);
        };
        let Some(accepted) = &checked.accepted else {
            return Ok(FileState::InProgress);
        };
        let bytes = std::fs::read(path).map_err(|error| SplitterError::io(path, error))?;
        Ok(if ContentHash::of(&bytes) == accepted.sha256 {
            FileState::Accepted
        } else {
            FileState::Changed
        })
    }

    pub fn name(&self) -> String {
        self.directory
            .canonicalize()
            .unwrap_or_else(|_| self.directory.clone())
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn accepted(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.state == FileState::Accepted)
            .count()
    }

    pub fn accepted_share(&self) -> f64 {
        crate::share(self.accepted(), self.files.len())
    }

    pub fn is_done(&self) -> bool {
        self.accepted() == self.files.len()
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.files.iter().any(|file| file.path == path)
    }

    /// The next file still to accept after the given one, starting over at the top.
    pub fn next_open(&self, after: &Path) -> Option<&FolderFile> {
        let start = self
            .files
            .iter()
            .position(|file| file.path == after)
            .map_or(0, |index| index + 1);
        self.files[start..]
            .iter()
            .chain(&self.files[..start])
            .find(|file| file.state.is_open() && file.path != after)
    }

    pub fn summary(&self) -> FolderSummary {
        self.files
            .iter()
            .filter(|file| file.state == FileState::Accepted)
            .filter_map(|file| file.checked.as_ref())
            .fold(FolderSummary::default(), |summary, checked| FolderSummary {
                files: summary.files + 1,
                columns_kept: summary.columns_kept + checked.kept_columns(),
                columns_split: summary.columns_split + checked.split_columns(),
                rows_written: summary.rows_written
                    + checked
                        .accepted
                        .as_ref()
                        .map_or(0, AcceptedFile::rows_written),
            })
    }
}
