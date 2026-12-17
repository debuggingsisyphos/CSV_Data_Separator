use crate::checklist::{AcceptedFile, Checklist, ColumnVerdict, FileChecklist};
use crate::csv_source::CsvSource;
use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use crate::problem::Problem;
use crate::profile::{ShapeCount, ShapeTally};
use crate::reading::ReadingSettings;
use crate::reading_findings::ReadingFinding;
use crate::recipe::Recipe;
use crate::warning::Warning;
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

/// The recipes a file's verdicts split it with, one per column, and the shapes its kept columns
/// are expected to show.
pub struct FilePlan {
    pub columns: Vec<String>,
    pub recipes: Vec<Recipe>,
    pub expected_shapes: Vec<(String, Vec<String>)>,
}

/// A column taken over from another file that a person should look at again, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnToReview {
    pub column: String,
    pub warnings: Vec<Warning>,
}

impl FilePlan {
    const SHAPES_NAMED: usize = 5;

    pub fn of(checked: &FileChecklist, workspace: &Workspace) -> Result<Self> {
        let mut plan = Self {
            columns: Vec::new(),
            recipes: Vec::new(),
            expected_shapes: Vec::new(),
        };
        for (column, verdict) in &checked.columns {
            match verdict {
                ColumnVerdict::Split { recipe, .. } => {
                    plan.recipes
                        .push(Recipe::load(&workspace.resolve_project_path(recipe))?);
                    plan.columns.push(column.clone());
                }
                ColumnVerdict::Keep { expected } if !expected.is_empty() => {
                    plan.expected_shapes
                        .push((column.clone(), expected.clone()));
                }
                ColumnVerdict::Keep { .. } => {}
            }
        }
        Ok(plan)
    }

    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty()
    }

    /// The columns whose recipe raises warnings about its split when run over the whole file,
    /// writing nothing (a different delimiter or encoding alone is no reason to look again), and
    /// the kept columns that show other shapes than expected.
    pub fn columns_to_review(
        &self,
        workspace: &Workspace,
        source: &CsvSource,
    ) -> Result<Vec<ColumnToReview>> {
        let report = workspace.dry_run(&self.recipes, source)?;
        let split = self
            .columns
            .iter()
            .zip(&report.recipes)
            .filter(|(_, recipe)| recipe.needs_review())
            .map(|(column, recipe)| ColumnToReview {
                column: column.clone(),
                warnings: recipe
                    .warnings
                    .iter()
                    .filter(|warning| warning.needs_review())
                    .cloned()
                    .collect(),
            });
        let mut kept = Vec::new();
        for (column, expected) in &self.expected_shapes {
            let shapes = ShapeTally::of(&source.column_values(column)?);
            if !shapes.meets(expected) {
                let unexpected: Vec<&ShapeCount> = shapes.unexpected(expected).collect();
                kept.push(ColumnToReview {
                    column: column.clone(),
                    warnings: vec![Warning::UnexpectedShapes {
                        column: column.clone(),
                        shapes: unexpected
                            .iter()
                            .take(Self::SHAPES_NAMED)
                            .map(|count| count.shape.compact_display())
                            .collect(),
                        rows: unexpected.iter().map(|count| count.row_count()).sum(),
                    }],
                });
            }
        }
        Ok(split.chain(kept).collect())
    }

    /// The names of the columns to review.
    pub fn columns_with_warnings(
        &self,
        workspace: &Workspace,
        source: &CsvSource,
    ) -> Result<Vec<String>> {
        Ok(self
            .columns_to_review(workspace, source)?
            .into_iter()
            .map(|review| review.column)
            .collect())
    }
}

/// What a file of a folder needs from a person, found without a person.
#[derive(Debug, Clone, PartialEq)]
pub enum FileCheck {
    Accepted,
    InProgress,
    /// The reading kept for it does not read it as a table at all.
    Unreadable(Problem),
    /// Read as kept for it, it shows findings that break the reading.
    ReadingDoesNotFit {
        findings: Vec<ReadingFinding>,
    },
    /// New, and no accepted file has the same columns.
    UnknownColumns,
    /// Its known recipes ran over it without warnings: it only needs to be accepted. Known from
    /// another file for a new file, from its own checks for a changed one.
    Ready {
        from: Option<String>,
    },
    /// Its known checks did not fit these columns, for the reasons given.
    NeedsReview {
        from: Option<String>,
        columns: Vec<ColumnToReview>,
    },
}

impl FileCheck {
    pub fn is_open(&self) -> bool {
        *self != Self::Accepted
    }
}

impl FolderFile {
    /// Checks the file against what the checklist knows: first that its reading still reads it,
    /// then a new file against an accepted file with the same columns and a changed one against
    /// its own checks, both with a dry run.
    pub fn check(
        &self,
        workspace: &Workspace,
        checklist: &Checklist,
        reading: &ReadingSettings,
    ) -> Result<FileCheck> {
        let known = match (self.state, &self.checked) {
            (FileState::Accepted, _) => return Ok(FileCheck::Accepted),
            (FileState::InProgress, _) => return Ok(FileCheck::InProgress),
            (FileState::Changed, Some(checked)) => Some((None, checked)),
            _ => None,
        };
        let source = match workspace.open_csv(&self.path, reading) {
            Ok(source) => source,
            Err(error) => return Ok(FileCheck::Unreadable(error.problem())),
        };
        let findings: Vec<ReadingFinding> = ReadingFinding::all_in(&source)?
            .into_iter()
            .filter(|finding| finding.kind.needs_a_look())
            .collect();
        if !findings.is_empty() {
            return Ok(FileCheck::ReadingDoesNotFit { findings });
        }
        let known = known.or_else(|| {
            checklist
                .accepted_with_columns(source.headers())
                .map(|(file, checked)| (Some(file.to_string()), checked))
        });
        let Some((from, checked)) = known else {
            return Ok(FileCheck::UnknownColumns);
        };
        let columns = FilePlan::of(checked, workspace)?.columns_to_review(workspace, &source)?;
        Ok(if columns.is_empty() {
            FileCheck::Ready { from }
        } else {
            FileCheck::NeedsReview { from, columns }
        })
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
