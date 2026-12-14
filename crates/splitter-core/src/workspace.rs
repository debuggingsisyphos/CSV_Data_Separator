use crate::apply::{ApplyJob, ApplyOptions, ApplyReport};
use crate::csv_source::{ColumnSample, CsvSource, DialectOverrides};
use crate::decision_log::DecisionLog;
use crate::error::{Result, SplitterError};
use crate::evaluation::{EvaluationReport, GoldStandard};
use crate::project::{Project, ProjectConfig};
use crate::recipe::Recipe;
use crate::session::{ReviewSession, SessionInput};
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

pub struct Workspace {
    project: Option<Project>,
    directory: PathBuf,
}

impl Workspace {
    const OUT_DIR: &'static str = "out";
    const CSV_EXTENSION: &'static str = "csv";
    const REPORT_EXTENSION: &'static str = "report.json";

    pub fn locate(directory: &Path) -> Self {
        Self {
            project: Project::discover(directory).ok(),
            directory: directory.to_path_buf(),
        }
    }

    pub fn of_project(project: Project) -> Self {
        Self {
            directory: project.root().to_path_buf(),
            project: Some(project),
        }
    }

    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    pub fn config(&self) -> ProjectConfig {
        self.project
            .as_ref()
            .map(|project| project.config().clone())
            .unwrap_or_else(|| ProjectConfig::named(""))
    }

    pub fn base_dir(&self) -> &Path {
        self.project
            .as_ref()
            .map_or(self.directory.as_path(), Project::root)
    }

    pub fn out_dir(&self) -> PathBuf {
        self.project
            .as_ref()
            .map_or_else(|| self.directory.join(Self::OUT_DIR), Project::out_dir)
    }

    pub fn open_csv(&self, path: &Path, overrides: DialectOverrides) -> Result<CsvSource> {
        let preferred = self.config().locale.preferred_delimiter();
        CsvSource::open(path, preferred, overrides)
    }

    pub fn sample(&self, source: &CsvSource, column: &str) -> Result<(ColumnSample, usize)> {
        let values = source.column_values(column)?;
        let rows = values.len();
        let sample_size = self.config().proposals.sample_size;
        Ok((
            ColumnSample::evenly_spaced(column, values, sample_size),
            rows,
        ))
    }

    pub fn decision_log(&self, recipe: &Recipe) -> Result<DecisionLog> {
        let settings = self.config().log;
        match &self.project {
            Some(project) => DecisionLog::in_directory(&project.log_dir(), &settings, &recipe.id),
            None => Ok(DecisionLog::discarding(&settings, &recipe.id)),
        }
    }

    pub fn start_review(&self, source: &CsvSource, recipe: Recipe) -> Result<ReviewSession> {
        let (sample, rows) = self.sample(source, &recipe.input.column)?;
        let log = self.decision_log(&recipe)?;
        ReviewSession::start(
            &sample,
            SessionInput::describe(source, rows),
            recipe,
            &self.config(),
            self.base_dir(),
            log,
        )
    }

    pub fn apply_options(&self) -> ApplyOptions {
        ApplyOptions {
            status_column: false,
            byte_order_mark: false,
            drift_tolerance: self.config().apply.drift_tolerance,
        }
    }

    pub fn default_output(&self, recipe: &Recipe, source: &CsvSource) -> PathBuf {
        let file_name = format!(
            "{}_{}.{}",
            recipe.name,
            source.fingerprint().short(),
            Self::CSV_EXTENSION
        );
        self.out_dir().join(file_name)
    }

    pub fn report_path(output: &Path) -> PathBuf {
        output.with_extension(Self::REPORT_EXTENSION)
    }

    pub fn apply(
        &self,
        recipe: &Recipe,
        source: &CsvSource,
        output: &Path,
        options: &ApplyOptions,
    ) -> Result<ApplyReport> {
        let compiled = recipe.compile(self.base_dir())?;
        let job = ApplyJob::new(recipe, &compiled, source)?;
        if let Some(directory) = output.parent() {
            std::fs::create_dir_all(directory)
                .map_err(|error| SplitterError::io(directory, error))?;
        }
        let file = File::create(output).map_err(|error| SplitterError::io(output, error))?;
        let report = job.run(BufWriter::new(file), options)?;
        report.save(&Self::report_path(output))?;
        Ok(report)
    }

    pub fn evaluate(&self, recipe: &Recipe, gold: &CsvSource) -> Result<EvaluationReport> {
        let compiled = recipe.compile(self.base_dir())?;
        let gold = GoldStandard::read(gold, recipe)?;
        Ok(gold.evaluate(recipe, &compiled))
    }
}
