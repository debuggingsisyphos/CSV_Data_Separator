use crate::csv_source::CsvSource;
use crate::error::{Result, SplitterError};
use crate::identity::ContentHash;
use crate::reading::ReadingSettings;
use crate::reading_findings::CharacterInventory;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const CHECKLIST_FORMAT_VERSION: u32 = 1;

/// What was decided about a column of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum ColumnVerdict {
    Keep {
        /// The common shapes of the column when it was kept, expected in the next files too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        expected: Vec<String>,
    },
    Split {
        recipe: String,
        #[serde(default)]
        done: bool,
    },
}

impl ColumnVerdict {
    pub fn keep() -> Self {
        Self::Keep {
            expected: Vec::new(),
        }
    }

    pub fn keep_expecting(expected: Vec<String>) -> Self {
        Self::Keep { expected }
    }

    pub fn is_keep(&self) -> bool {
        matches!(self, Self::Keep { .. })
    }

    pub fn is_settled(&self) -> bool {
        match self {
            Self::Keep { .. } => true,
            Self::Split { done, .. } => *done,
        }
    }
}

/// A file the person accepted: its content at the time, and the output written for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcceptedFile {
    pub sha256: ContentHash,
    pub rows: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The unusual characters of its cells, so that a later file of the folder can tell which
    /// characters it brings anew.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub characters: Option<BTreeSet<char>>,
}

impl AcceptedFile {
    /// The file as accepted now, with the output written for it.
    pub fn of(source: &CsvSource, rows: usize, output: Option<String>) -> Result<Self> {
        let characters = CharacterInventory::of(source)?
            .unusual
            .into_keys()
            .collect();
        Ok(Self {
            sha256: source.fingerprint().clone(),
            rows,
            output,
            characters: Some(characters),
        })
    }

    pub fn rows_written(&self) -> usize {
        if self.output.is_some() { self.rows } else { 0 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileChecklist {
    /// How this file is read when it differs from its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<ReadingSettings>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub columns: BTreeMap<String, ColumnVerdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted: Option<AcceptedFile>,
}

impl FileChecklist {
    fn is_empty(&self) -> bool {
        self.reading.is_none() && self.columns.is_empty() && self.accepted.is_none()
    }

    pub fn kept_columns(&self) -> usize {
        self.columns
            .values()
            .filter(|verdict| verdict.is_keep())
            .count()
    }

    pub fn split_columns(&self) -> usize {
        self.columns.len() - self.kept_columns()
    }

    /// Whether the verdicts cover exactly these columns, in any order.
    pub fn covers_columns(&self, headers: &[String]) -> bool {
        headers.len() == self.columns.len()
            && headers
                .iter()
                .all(|header| self.columns.contains_key(header))
    }
}

/// How the files of a folder are read, unless a file says otherwise.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderChecklist {
    #[serde(default)]
    pub reading: ReadingSettings,
}

/// How the files of a project are read and what was decided about their columns, kept in a
/// human-readable file. Folders and files are named by their path in the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checklist {
    pub format_version: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub folders: BTreeMap<String, FolderChecklist>,
    #[serde(default)]
    pub files: BTreeMap<String, FileChecklist>,
}

impl Default for Checklist {
    fn default() -> Self {
        Self {
            format_version: CHECKLIST_FORMAT_VERSION,
            folders: BTreeMap::new(),
            files: BTreeMap::new(),
        }
    }
}

impl Checklist {
    const FOLDER_SEPARATOR: char = '/';
    const PROJECT_FOLDER: &'static str = ".";

    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path).map_err(|error| SplitterError::io(path, error))?;
        toml_edit::de::from_str(&text)
            .map_err(|error| SplitterError::syntax(path, &text, error.span(), error.message()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml_edit::ser::to_string_pretty(self).expect("a checklist always serializes");
        crate::replacing_file::ReplacingFile::write_all_to(path, text.as_bytes())
    }

    pub fn file(&self, file: &str) -> Option<&FileChecklist> {
        self.files.get(file)
    }

    pub fn verdict(&self, file: &str, column: &str) -> Option<&ColumnVerdict> {
        self.files.get(file)?.columns.get(column)
    }

    /// The file's own reading, else its folder's, else the default one.
    pub fn reading_for(&self, file: &str) -> ReadingSettings {
        let own = self
            .files
            .get(file)
            .and_then(|checked| checked.reading.clone());
        own.or_else(|| {
            let folder = self.folders.get(Self::folder_of(file))?;
            Some(folder.reading.clone())
        })
        .unwrap_or_default()
    }

    /// A file read in another way than its folder keeps its own reading; changing the reading
    /// reopens an accepted file, since its output would change.
    pub fn set_reading(&mut self, file: &str, reading: ReadingSettings) {
        if self.reading_for(file) == reading {
            return;
        }
        let folder_reading = self
            .folders
            .get(Self::folder_of(file))
            .map(|folder| folder.reading.clone())
            .unwrap_or_default();
        let checked = self.files.entry(file.to_string()).or_default();
        checked.accepted = None;
        checked.reading = (reading != folder_reading).then_some(reading);
        self.forget_if_empty(file);
    }

    /// Whether the file's reading was confirmed, for the file or for its folder.
    pub fn has_confirmed_reading(&self, file: &str) -> bool {
        let own = self
            .files
            .get(file)
            .is_some_and(|checked| checked.reading.is_some());
        own || self.folders.contains_key(Self::folder_of(file))
    }

    /// Keeps a confirmed reading: the first one confirmed in a folder becomes the folder's, for
    /// its next files, and follows that file's changes until another file is worked on; after
    /// that a file keeps its own where it differs. Files of the folder that were worked on
    /// before keep the reading they had.
    pub fn confirm_reading(&mut self, file: &str, reading: ReadingSettings) {
        let folder = Self::folder_of(file).to_string();
        if self.folders.contains_key(&folder) && self.has_others_beside(file) {
            self.set_reading(file, reading);
            return;
        }
        let before = self.reading_for(file);
        let earlier_reading = ReadingSettings::default();
        if reading != earlier_reading {
            for (other, checked) in &mut self.files {
                let in_folder = Self::folder_of(other) == folder && other != file;
                if in_folder && checked.reading.is_none() {
                    checked.reading = Some(earlier_reading.clone());
                }
            }
        }
        self.folders.insert(
            folder,
            FolderChecklist {
                reading: reading.clone(),
            },
        );
        if let Some(checked) = self.files.get_mut(file) {
            checked.reading = None;
            if before != reading {
                checked.accepted = None;
            }
        }
        self.forget_if_empty(file);
    }

    fn has_others_beside(&self, file: &str) -> bool {
        let folder = Self::folder_of(file);
        self.files
            .keys()
            .any(|other| other != file && Self::folder_of(other) == folder)
    }

    fn folder_of(file: &str) -> &str {
        file.rsplit_once(Self::FOLDER_SEPARATOR)
            .map_or(Self::PROJECT_FOLDER, |(folder, _)| folder)
    }

    /// Changing a verdict reopens an accepted file.
    pub fn set_verdict(&mut self, file: &str, column: &str, verdict: Option<ColumnVerdict>) {
        let checked = self.files.entry(file.to_string()).or_default();
        checked.accepted = None;
        let columns = &mut checked.columns;
        match verdict {
            Some(verdict) => {
                columns.insert(column.to_string(), verdict);
            }
            None => {
                columns.remove(column);
            }
        }
        self.forget_if_empty(file);
    }

    fn forget_if_empty(&mut self, file: &str) {
        if self.files.get(file).is_some_and(FileChecklist::is_empty) {
            self.files.remove(file);
        }
    }

    pub fn accept(&mut self, file: &str, accepted: AcceptedFile) {
        self.files.entry(file.to_string()).or_default().accepted = Some(accepted);
    }

    pub fn has_accepted_files(&self) -> bool {
        self.files
            .values()
            .any(|checked| checked.accepted.is_some())
    }

    /// The unusual characters of the accepted files in the file's folder, the file itself left
    /// out; `None` while none of them knows its characters.
    pub fn characters_beside(&self, file: &str) -> Option<BTreeSet<char>> {
        let folder = Self::folder_of(file);
        let known: Vec<&BTreeSet<char>> = self
            .files
            .iter()
            .filter(|(other, _)| other.as_str() != file && Self::folder_of(other) == folder)
            .filter_map(|(_, checked)| checked.accepted.as_ref()?.characters.as_ref())
            .collect();
        (!known.is_empty()).then(|| known.into_iter().flatten().copied().collect())
    }

    /// The last accepted file, in name order, with exactly these columns: its verdicts can be
    /// taken over by a file of the same shape.
    pub fn accepted_with_columns(&self, headers: &[String]) -> Option<(&str, &FileChecklist)> {
        self.files
            .iter()
            .rev()
            .find(|(_, checked)| checked.accepted.is_some() && checked.covers_columns(headers))
            .map(|(file, checked)| (file.as_str(), checked))
    }
}

#[cfg(test)]
mod confirming {
    use super::*;
    use crate::reading::RowNumber;

    #[test]
    fn the_first_confirmed_reading_of_a_folder_becomes_the_folders() {
        let from_row_two = ReadingSettings::default().with_header_row(RowNumber::at_index(1));
        let mut checklist = Checklist::default();
        checklist.set_verdict("exporte/alt.csv", "A", Some(ColumnVerdict::keep()));
        assert!(!checklist.has_confirmed_reading("exporte/neu.csv"));

        checklist.confirm_reading("exporte/neu.csv", from_row_two.clone());
        assert!(checklist.has_confirmed_reading("exporte/naechste.csv"));
        assert_eq!(checklist.reading_for("exporte/naechste.csv"), from_row_two);
        assert_eq!(
            checklist.reading_for("exporte/alt.csv"),
            ReadingSettings::default()
        );
        assert!(checklist.file("exporte/neu.csv").is_none());

        checklist.confirm_reading("exporte/anders.csv", ReadingSettings::default());
        assert_eq!(
            checklist.file("exporte/anders.csv").unwrap().reading,
            Some(ReadingSettings::default())
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reading::RowNumber;

    const FILE: &str = "exporte/januar/artikel.csv";

    fn from_row(number: &str) -> ReadingSettings {
        ReadingSettings::default().with_header_row(number.parse::<RowNumber>().unwrap())
    }

    #[test]
    fn a_file_is_read_as_its_folder_unless_it_has_its_own_reading() {
        let mut checklist = Checklist::default();
        assert_eq!(checklist.reading_for(FILE), ReadingSettings::default());
        checklist.folders.insert(
            "exporte/januar".to_string(),
            FolderChecklist {
                reading: from_row("4"),
            },
        );
        assert_eq!(checklist.reading_for(FILE), from_row("4"));
        assert_eq!(
            checklist.reading_for("artikel.csv"),
            ReadingSettings::default()
        );

        checklist.set_reading(FILE, from_row("2"));
        assert_eq!(checklist.reading_for(FILE), from_row("2"));
        checklist.set_reading(FILE, from_row("4"));
        assert!(
            checklist.file(FILE).is_none(),
            "the folder's reading is not repeated"
        );
    }

    #[test]
    fn a_new_reading_reopens_an_accepted_file_and_is_kept_with_its_verdicts() {
        let mut checklist = Checklist::default();
        checklist.set_verdict(FILE, "Preis", Some(ColumnVerdict::keep()));
        checklist.accept(
            FILE,
            AcceptedFile {
                sha256: ContentHash::of(b"x"),
                characters: None,
                rows: 1,
                output: None,
            },
        );
        checklist.set_reading(FILE, from_row("3"));
        assert!(checklist.file(FILE).unwrap().accepted.is_none());
        checklist.set_verdict(FILE, "Preis", None);
        assert_eq!(checklist.reading_for(FILE), from_row("3"));
    }

    #[test]
    fn a_checklist_without_readings_is_written_as_before() {
        let mut checklist = Checklist::default();
        checklist.set_verdict(FILE, "Preis", Some(ColumnVerdict::keep()));
        let text = toml_edit::ser::to_string_pretty(&checklist).unwrap();
        assert!(!text.contains("folders"), "{text}");
        assert!(!text.contains("reading"), "{text}");
    }
}
