use crate::file_checks::FileChecks;
use crate::file_dialog::FileChoice;
use crate::graphics::{ShareBar, ShareRing};
use crate::language::texts;
use crate::notices::{InlineError, Offer, Remedy, StatusLine};
use crate::opened_csv::OpenedCsv;
use crate::proposal_view::PatternCheck;
use crate::review::Command;
use crate::widgets::{VALUE_SEPARATOR, path_label, primary_button};
use eframe::egui::{
    Button, ComboBox, Context, DragValue, Grid, RichText, ScrollArea, TextEdit, TextStyle, Ui,
    Window,
};
use splitter_core::{
    ApplyOptions, ApplyReport, EvaluationReport, FieldStatus, Fix, PlanReport, Recipe,
    ReviewSession, StatusTally, StepKind, StepReport, Workspace,
};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

const DIALOG_WIDTH: f32 = 640.0;
const PAGE_WIDTH: f32 = 960.0;

fn share_cell(ui: &mut Ui, share: f64) {
    ui.horizontal(|ui| {
        ui.add(ShareBar::new(share));
        ui.label(texts().percent(share));
    });
}

pub struct ManualRuleDialog {
    open: bool,
    kind: StepKind,
    column: String,
    pattern: String,
    check: PatternCheck,
}

impl Default for ManualRuleDialog {
    fn default() -> Self {
        Self {
            open: true,
            kind: StepKind::ExtractValue,
            column: String::new(),
            pattern: String::new(),
            check: PatternCheck::default(),
        }
    }
}

impl ManualRuleDialog {
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn show(&mut self, context: &Context, session: &ReviewSession) -> Option<Command> {
        let mut open = self.open;
        let command = Window::new(texts().manual_rule_title)
            .open(&mut open)
            .default_width(DIALOG_WIDTH)
            .show(context, |ui| self.contents(ui, session))
            .and_then(|response| response.inner.flatten());
        self.open = open;
        command
    }

    fn contents(&mut self, ui: &mut Ui, session: &ReviewSession) -> Option<Command> {
        let problem = (self.kind.produces_column() && !self.column.trim().is_empty())
            .then(|| session.check_column_name(&self.column).err())
            .flatten();
        Grid::new("manual_rule").num_columns(2).show(ui, |ui| {
            ui.label(texts().step_kind);
            ComboBox::from_id_salt("manual_kind")
                .selected_text(texts().step_kind(self.kind))
                .show_ui(ui, |ui| {
                    for kind in StepKind::ALL {
                        ui.selectable_value(&mut self.kind, kind, texts().step_kind(kind));
                    }
                });
            ui.end_row();
            if self.kind.produces_column() {
                ui.label(texts().column_name);
                ui.vertical(|ui| {
                    ui.text_edit_singleline(&mut self.column);
                    InlineError(problem.as_ref()).show(ui);
                });
                ui.end_row();
            }
            ui.label(texts().regex);
            ui.add(
                TextEdit::singleline(&mut self.pattern)
                    .font(TextStyle::Monospace)
                    .desired_width(f32::INFINITY),
            );
            ui.end_row();
        });
        self.check.show(ui, session, self.kind, &self.pattern);
        let named = !self.kind.produces_column() || session.check_column_name(&self.column).is_ok();
        let addable = named && self.check.is_valid();
        ui.add_enabled(addable, Button::new(texts().add_rule))
            .clicked()
            .then(|| Command::AddManual {
                kind: self.kind,
                column: self.column.clone(),
                pattern: self.pattern.clone(),
            })
    }
}

struct AppliedFile {
    output: PathBuf,
    report: PlanReport,
}

/// The output being written on a thread of its own, so that the window keeps answering. The
/// thread reads the file again as it is read here, which a file in memory cannot be lent for.
struct RunningApply {
    output: PathBuf,
    finished: Receiver<splitter_core::Result<PlanReport>>,
}

impl RunningApply {
    const LOOK_AGAIN: Duration = Duration::from_millis(100);

    fn start(
        opened: &OpenedCsv,
        recipes: &[Recipe],
        output: PathBuf,
        options: ApplyOptions,
    ) -> Self {
        let workspace = opened.workspace.clone();
        let input = opened.path.clone();
        let reading = opened.source.reading().clone();
        let recipes = recipes.to_vec();
        let target = output.clone();
        let (sender, finished) = channel();
        std::thread::spawn(move || {
            let report = workspace
                .open_csv(&input, &reading)
                .and_then(|source| workspace.apply(&recipes, &source, &target, &options));
            let _ = sender.send(report);
        });
        Self { output, finished }
    }
}

pub struct ApplyPage {
    default_output: String,
    output: String,
    status_column: bool,
    byte_order_mark: bool,
    running: Option<RunningApply>,
    applied: Option<AppliedFile>,
    status: StatusLine,
}

impl ApplyPage {
    pub fn new(default_output: &Path, workspace: &Workspace) -> Self {
        let default_output = default_output.display().to_string();
        let defaults = workspace.apply_options();
        Self {
            output: default_output.clone(),
            default_output,
            status_column: defaults.status_column,
            byte_order_mark: defaults.byte_order_mark,
            running: None,
            applied: None,
            status: StatusLine::default(),
        }
    }

    pub fn retarget(&mut self, default_output: &Path) {
        let default_output = default_output.display().to_string();
        if self.output == self.default_output {
            self.output = default_output.clone();
        }
        self.default_output = default_output;
    }

    pub fn show(&mut self, ui: &mut Ui, opened: &OpenedCsv, recipes: &[Recipe]) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(PAGE_WIDTH);
            ui.heading(texts().apply_title);
            self.contents(ui, opened, recipes);
        });
    }

    pub fn contents(&mut self, ui: &mut Ui, opened: &OpenedCsv, recipes: &[Recipe]) {
        ui.horizontal(|ui| {
            ui.label(texts().apply_intro);
            path_label(ui, &opened.path);
        });
        Grid::new("apply_form").num_columns(2).show(ui, |ui| {
            ui.label(texts().output_file);
            let chosen = FileChoice::SaveCsv.field(ui, &mut self.output);
            self.status.report(chosen);
            ui.end_row();
        });
        ui.checkbox(&mut self.status_column, texts().status_column)
            .on_hover_text(texts().status_column_hint);
        ui.checkbox(&mut self.byte_order_mark, texts().byte_order_mark)
            .on_hover_text(texts().byte_order_mark_hint);
        let run = primary_button(ui, texts().run_apply);
        if ui.add_enabled(self.running.is_none(), run).clicked() {
            self.run(opened, recipes);
        }
        self.follow_running(ui);
        let offers = [
            Offer::Act(Fix::Retry),
            Offer::ChooseFile(Fix::ChooseOtherFile, FileChoice::SaveCsv),
        ];
        match self.status.show_offering(ui, &offers) {
            Some(Remedy::Act(_)) => self.run(opened, recipes),
            Some(Remedy::FileChosen(output)) => {
                self.output = output.display().to_string();
                self.run(opened, recipes);
            }
            None => {}
        }
        if let Some(applied) = &self.applied {
            Self::show_report(ui, applied);
        }
    }

    fn run(&mut self, opened: &OpenedCsv, recipes: &[Recipe]) {
        let output = PathBuf::from(self.output.trim());
        let options = ApplyOptions {
            status_column: self.status_column,
            byte_order_mark: self.byte_order_mark,
            ..opened.workspace.apply_options()
        };
        self.status.clear();
        self.applied = None;
        self.running = Some(RunningApply::start(opened, recipes, output, options));
    }

    /// Shows that the output is being written, and its report once it is.
    fn follow_running(&mut self, ui: &mut Ui) {
        let Some(running) = &self.running else {
            return;
        };
        match running.finished.try_recv() {
            Ok(report) => {
                let output = running.output.clone();
                self.running = None;
                self.applied = self
                    .status
                    .report(report)
                    .map(|report| AppliedFile { output, report });
            }
            Err(TryRecvError::Empty) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(texts().writing_output);
                });
                ui.ctx().request_repaint_after(RunningApply::LOOK_AGAIN);
            }
            Err(TryRecvError::Disconnected) => self.running = None,
        }
    }

    fn show_report(ui: &mut Ui, applied: &AppliedFile) {
        let report = &applied.report;
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} {}",
                texts().rows.of(report.rows),
                texts().written_to
            ));
            path_label(ui, &applied.output);
            ui.separator();
            ui.weak(texts().report);
            path_label(ui, &Workspace::report_path(&applied.output));
        });
        let several = report.recipes.len() > 1;
        for recipe in &report.recipes {
            if several {
                ui.add_space(ui.spacing().item_spacing.y);
                ui.strong(format!("{} {}", texts().recipe, recipe.recipe));
            }
            Self::show_recipe_report(ui, recipe);
        }
    }

    fn show_recipe_report(ui: &mut Ui, report: &ApplyReport) {
        Grid::new(("apply_report", &report.recipe))
            .striped(true)
            .show(ui, |ui| {
                ui.strong(texts().column);
                ui.strong(texts().coverage);
                ui.strong(texts().field_status(FieldStatus::NotMentioned));
                ui.strong(texts().field_status(FieldStatus::Corrected));
                ui.strong(texts().needs_attention);
                ui.end_row();
                for step in &report.steps {
                    ui.label(&step.column);
                    share_cell(ui, step.coverage);
                    ui.label(texts().number(step.rows_with(FieldStatus::NotMentioned)));
                    ui.label(texts().number(step.rows_with(FieldStatus::Corrected)));
                    Self::attention_cell(ui, step);
                    ui.end_row();
                }
            });
        ui.label(format!(
            "{}: {}",
            texts().residual_rows,
            texts().number(report.residual.non_empty_rows)
        ));
        for warning in &report.warnings {
            ui.colored_label(ui.visuals().warn_fg_color, texts().warning(warning));
        }
    }

    /// The rows that need attention, counted by status, with Show rows listing examples of them.
    fn attention_cell(ui: &mut Ui, step: &StepReport) {
        let needing_attention: Vec<(&FieldStatus, &StatusTally)> = step
            .statuses
            .iter()
            .filter(|(status, _)| status.is_worth_a_look())
            .collect();
        ui.horizontal(|ui| {
            let counts: Vec<String> = needing_attention
                .iter()
                .filter(|(status, _)| status.needs_attention())
                .map(|(status, tally)| format!("{} {}", tally.rows, texts().field_status(**status)))
                .collect();
            ui.colored_label(ui.visuals().warn_fg_color, counts.join(", "));
            if needing_attention.is_empty() {
                return;
            }
            ui.menu_button(texts().show_rows, |ui| {
                for (status, tally) in &needing_attention {
                    ui.strong(texts().field_status(**status));
                    ui.label(tally.examples.join(VALUE_SEPARATOR));
                }
                ui.weak(texts().show_rows_hint);
            });
        });
    }
}

/// The whole file written once, each finished column split with its own recipe.
pub struct FileOutputPage {
    recipes: Vec<Recipe>,
    unfinished: Vec<String>,
    apply: ApplyPage,
}

impl FileOutputPage {
    const SECTION_SPACING: f32 = 12.0;

    pub fn of(checks: &FileChecks) -> anyhow::Result<Self> {
        let recipes = checks.finished_recipes()?;
        let opened = &checks.opened;
        let output = opened.workspace.file_output(&opened.source);
        Ok(Self {
            recipes,
            unfinished: checks.unfinished_columns(),
            apply: ApplyPage::new(&output, &opened.workspace),
        })
    }

    /// Returns true when the user goes back to the columns.
    pub fn show(&mut self, ui: &mut Ui, opened: &OpenedCsv) -> bool {
        ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.set_max_width(PAGE_WIDTH);
                let back = ui
                    .horizontal(|ui| {
                        let back = ui.button(texts().back_to_columns).clicked();
                        ui.heading(texts().file_output_title);
                        back
                    })
                    .inner;
                ui.add_space(Self::SECTION_SPACING);
                self.recipe_list(ui);
                ui.add_space(Self::SECTION_SPACING);
                self.apply.contents(ui, opened, &self.recipes);
                back
            })
            .inner
    }

    fn recipe_list(&self, ui: &mut Ui) {
        Grid::new("file_output_recipes")
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                ui.strong(texts().column);
                ui.strong(texts().recipe);
                ui.end_row();
                for recipe in &self.recipes {
                    ui.label(&recipe.input.column);
                    ui.label(&recipe.name);
                    ui.end_row();
                }
            });
        if !self.unfinished.is_empty() {
            let left_out = self.unfinished.join(VALUE_SEPARATOR);
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} {left_out}", texts().left_out),
            );
        }
    }
}

pub struct TestPage {
    gold: String,
    min_row_accuracy: f64,
    report: Option<EvaluationReport>,
    status: StatusLine,
}

impl TestPage {
    const PERCENT: f64 = 100.0;
    const MISMATCHES_SHOWN: usize = 100;

    pub fn new(gold: Option<PathBuf>) -> Self {
        Self {
            gold: gold
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            min_row_accuracy: EvaluationReport::DEFAULT_MIN_ROW_ACCURACY * Self::PERCENT,
            report: None,
            status: StatusLine::default(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, workspace: &Workspace, recipe: &Recipe) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(PAGE_WIDTH);
            ui.heading(texts().test_title);
            ui.weak(texts().test_intro);
            self.contents(ui, workspace, recipe);
        });
    }

    fn contents(&mut self, ui: &mut Ui, workspace: &Workspace, recipe: &Recipe) {
        Grid::new("test_form").num_columns(2).show(ui, |ui| {
            ui.label(texts().gold_file);
            let chosen = FileChoice::OpenCsv.field(ui, &mut self.gold);
            self.status.report(chosen);
            ui.end_row();
            ui.label(texts().min_row_accuracy);
            ui.add(
                DragValue::new(&mut self.min_row_accuracy)
                    .range(0.0..=Self::PERCENT)
                    .suffix(" %"),
            );
            ui.end_row();
        });
        let run = primary_button(ui, texts().run_test);
        if ui.add(run).clicked() {
            let report = Self::evaluate(workspace, recipe, Path::new(self.gold.trim()));
            self.report = self.status.report(report);
            if self.report.is_some() {
                self.status.clear();
            }
        }
        self.status.show(ui);
        if let Some(report) = &self.report {
            self.show_report(ui, report);
        }
    }

    fn evaluate(
        workspace: &Workspace,
        recipe: &Recipe,
        gold: &Path,
    ) -> anyhow::Result<EvaluationReport> {
        let gold = workspace.open_csv(gold, &workspace.reading_of(gold)?)?;
        Ok(workspace.evaluate(recipe, &gold)?)
    }

    fn show_report(&self, ui: &mut Ui, report: &EvaluationReport) {
        ui.separator();
        Grid::new("column_accuracy").striped(true).show(ui, |ui| {
            for column in &report.columns {
                ui.label(&column.column);
                share_cell(ui, column.accuracy);
                if !column.produced {
                    ui.colored_label(ui.visuals().warn_fg_color, texts().not_produced);
                }
                ui.end_row();
            }
        });
        let minimum = self.min_row_accuracy / Self::PERCENT;
        let verdict = if report.meets(minimum) {
            RichText::new(texts().passed).strong()
        } else {
            RichText::new(texts().failed).color(ui.visuals().error_fg_color)
        };
        ui.horizontal(|ui| {
            ShareRing::labelled(ui, report.row_accuracy, texts().row_accuracy);
            ui.weak(format!(
                "({} {})",
                texts().minimum,
                texts().percent(minimum)
            ));
            ui.label(verdict);
        });
        if report.mismatches.is_empty() {
            return;
        }
        ui.strong(format!(
            "{} ({})",
            texts().mismatches,
            report.mismatches.len()
        ));
        ScrollArea::horizontal().show(ui, |ui| {
            Grid::new("mismatches").striped(true).show(ui, |ui| {
                for heading in [
                    texts().line,
                    texts().column,
                    texts().expected,
                    texts().actual,
                    texts().original,
                ] {
                    ui.strong(heading);
                }
                ui.end_row();
                for mismatch in report.mismatches.iter().take(Self::MISMATCHES_SHOWN) {
                    ui.label(mismatch.line.to_string());
                    ui.label(&mismatch.column);
                    ui.label(&mismatch.expected);
                    ui.label(&mismatch.actual);
                    ui.weak(&mismatch.original);
                    ui.end_row();
                }
            });
        });
    }
}
