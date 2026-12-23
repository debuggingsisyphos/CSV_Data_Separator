use crate::app::Transition;
use crate::file_preview::{ChangedCells, FilePreview, PreviewSource};
use crate::file_screen::FileScreen;
use crate::language::{Layer, ReadingTexts, columns_listed, texts};
use crate::notices::StatusLine;
use crate::opened_csv::{OpenedCsv, SessionReadings};
use crate::rule_editor::{CharacterList, EditorOutcome, RuleEditor};
use crate::widgets::{LayerRail, StepBar, StepMove, VALUE_SEPARATOR, file_name};
use eframe::egui::{CentralPanel, ComboBox, Grid, Id, Modal, Panel, RichText, ScrollArea, Ui};
use splitter_core::{
    ChangeIndex, CharacterInventory, CsvDialect, CsvFolder, Delimiter, DelimiterOrigin, Fix,
    NormalizeOp, PreparationRule, ReadingChange, ReadingDoubt, ReadingFinding, ReadingPreview,
    ReadingSettings, Remedy, RowNumber, TextEncoding, Workspace,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

/// What the reading found over the whole file, besides the rows: which cells the rules change,
/// what looks off and the characters.
struct FileFindings {
    changes: ChangeIndex,
    changed: ChangedCells,
    findings: Vec<ReadingFinding>,
    characters: CharacterInventory,
}

impl FileFindings {
    fn of(preview: &ReadingPreview) -> anyhow::Result<Option<Self>> {
        let Some(source) = preview.source() else {
            return Ok(None);
        };
        let changes = source.changes()?;
        Ok(Some(Self {
            changed: ChangedCells::of(&changes, preview),
            changes,
            findings: ReadingFinding::all_in(source)?,
            characters: CharacterInventory::of(source)?,
        }))
    }

    /// How many cells the rule at this place among the rules that run changes.
    fn cells_changed_by(&self, rule: usize) -> Option<usize> {
        (rule < self.changes.rules()).then(|| self.changes.cells_changed_by(rule).len())
    }
}

enum Analysed {
    Preview(Arc<ReadingPreview>),
    Findings(Option<FileFindings>),
    Failed(anyhow::Error),
}

/// The file read on a thread of its own: the rows first, then the findings over the whole file.
/// A new reading replaces the receiver, so an older run can no longer deliver.
struct BackgroundReading(Receiver<Analysed>);

impl BackgroundReading {
    fn start(path: PathBuf, preferred_delimiter: u8, reading: ReadingSettings) -> Self {
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            let preview = match ReadingPreview::read(&path, preferred_delimiter, &reading) {
                Ok(preview) => Arc::new(preview),
                Err(error) => {
                    let _ = sender.send(Analysed::Failed(error.into()));
                    return;
                }
            };
            if sender.send(Analysed::Preview(Arc::clone(&preview))).is_ok() {
                let found = FileFindings::of(&preview);
                let _ = sender.send(found.map_or_else(Analysed::Failed, Analysed::Findings));
            }
        });
        Self(receiver)
    }
}

/// A preparation rule in the list, switched on or off; switching it off is its undo.
struct RuleEntry {
    rule: PreparationRule,
    on: bool,
}

#[derive(Clone)]
enum Action {
    Back,
    Confirm,
    Keep,
    CancelConfirming,
}

/// Layer 1: how the file is read and prepared, with the whole file as read, what looks off, the
/// rules and the characters. Confirming keeps the reading for the file, and for its folder when
/// the folder has none yet.
pub struct ReadingScreen {
    path: PathBuf,
    workspace: Workspace,
    settings: ReadingSettings,
    rules: Vec<RuleEntry>,
    preview: Option<Arc<ReadingPreview>>,
    findings: Option<FileFindings>,
    background: Option<BackgroundReading>,
    grid: FilePreview,
    editor: Option<RuleEditor>,
    characters_open: bool,
    confirming: Option<ReadingChange>,
    return_to: Option<Box<FileScreen>>,
    doubt: Option<ReadingDoubt>,
    status: StatusLine,
}

impl ReadingScreen {
    const SETTINGS_WIDTH: f32 = 330.0;
    const FINDINGS_HEIGHT: f32 = 170.0;
    const SECTION_SPACING: f32 = 12.0;
    const FORM_SPACING: [f32; 2] = [12.0, 8.0];
    const COMBO_WIDTH: f32 = 170.0;
    const REPAINT: Duration = Duration::from_millis(100);
    const EARLIER_ROW: &'static str = "◂";
    const LATER_ROW: &'static str = "▸";
    const RUN_EARLIER: &'static str = "⬆";
    const RUN_LATER: &'static str = "⬇";
    const REMOVE: &'static str = "×";

    fn new(
        path: &Path,
        workspace: Workspace,
        reading: ReadingSettings,
        doubt: Option<ReadingDoubt>,
    ) -> Self {
        let rules = reading
            .prepare
            .iter()
            .map(|rule| RuleEntry {
                rule: rule.clone(),
                on: true,
            })
            .collect();
        let mut screen = Self {
            path: path.to_path_buf(),
            workspace,
            settings: ReadingSettings {
                prepare: Vec::new(),
                ..reading
            },
            rules,
            preview: None,
            findings: None,
            background: None,
            grid: FilePreview::default(),
            editor: None,
            characters_open: false,
            confirming: None,
            return_to: None,
            doubt,
            status: StatusLine::default(),
        };
        screen.read_again();
        screen
    }

    /// Layer 1 again for a file whose columns are being checked; going back returns to them.
    pub fn revisit(file: Box<FileScreen>) -> Self {
        let path = file.path().to_path_buf();
        let reading = file.reading().clone();
        let mut screen = Self::new(&path, file.workspace().clone(), reading, None);
        screen.return_to = Some(file);
        screen
    }

    /// Where opening a file leads: past layer 1 to the columns when the file passes it, else to
    /// its reading, with the reason.
    pub fn open(path: &Path) -> anyhow::Result<Transition> {
        let workspace = OpenedCsv::workspace_of(path)?;
        let reading = OpenedCsv::reading_in(&workspace, path)?;
        if workspace.project().is_none() {
            return Ok(match SessionReadings::of(path) {
                Some(_) => Transition::OpenFile(Box::new(FileScreen::open(path)?)),
                None => Self::stop(path, workspace, reading, ReadingDoubt::NotConfirmed),
            });
        }
        let Ok(source) = workspace.open_csv(path, &reading) else {
            return Ok(Self::stop(
                path,
                workspace,
                reading,
                ReadingDoubt::NotConfirmed,
            ));
        };
        match workspace.reading_doubt(path, &source)? {
            Some(doubt) => Ok(Self::stop(path, workspace, reading, doubt)),
            None => {
                let opened = OpenedCsv::of_source(workspace, path, source)?;
                Ok(Transition::OpenFile(Box::new(FileScreen::opened(opened)?)))
            }
        }
    }

    fn stop(
        path: &Path,
        workspace: Workspace,
        reading: ReadingSettings,
        doubt: ReadingDoubt,
    ) -> Transition {
        Transition::ReadFile(Box::new(Self::new(path, workspace, reading, Some(doubt))))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The reading as set on the page: the settings and the rules that are on.
    fn reading(&self) -> ReadingSettings {
        let prepare = self
            .rules
            .iter()
            .filter(|entry| entry.on)
            .map(|entry| entry.rule.clone())
            .collect();
        ReadingSettings {
            prepare,
            ..self.settings.clone()
        }
    }

    fn read_again(&mut self) {
        let preferred = self.workspace.config().locale.preferred_delimiter();
        self.findings = None;
        self.background = Some(BackgroundReading::start(
            self.path.clone(),
            preferred,
            self.reading(),
        ));
    }

    /// Takes what the background reading delivered; true while it is still at work.
    fn receive(&mut self) -> bool {
        let Some(BackgroundReading(receiver)) = &self.background else {
            return false;
        };
        loop {
            match receiver.try_recv() {
                Ok(Analysed::Preview(preview)) => {
                    self.preview = Some(preview);
                    self.grid.reset();
                }
                Ok(Analysed::Findings(findings)) => self.findings = findings,
                Ok(Analysed::Failed(error)) => self.status.error(error),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => {
                    self.background = None;
                    return false;
                }
            }
        }
    }

    /// Whether the page shows what the settings and rules read now.
    fn is_settled(&self) -> bool {
        self.background.is_none()
            && self
                .preview
                .as_ref()
                .is_some_and(|preview| preview.source().is_some())
    }

    pub fn show(&mut self, ui: &mut Ui, folder: Option<&CsvFolder>) -> Option<Transition> {
        if self.receive() {
            ui.ctx().request_repaint_after(Self::REPAINT);
        }
        Panel::top("reading_header").show(ui, |ui| self.header(ui, folder));
        let listening = self.editor.is_none() && self.confirming.is_none();
        let mut action = self
            .step_bar(folder.is_some())
            .listening(listening)
            .show(ui);
        LayerRail::at(Layer::File)
            .detail(Layer::File, file_name(&self.path))
            .show(ui);
        let mut changed = Panel::left("reading_settings")
            .resizable(true)
            .default_size(Self::SETTINGS_WIDTH)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .show(ui, |ui| self.settings_and_rules(ui))
                    .inner
            })
            .inner;
        changed |= Panel::bottom("reading_findings")
            .resizable(true)
            .default_size(Self::FINDINGS_HEIGHT)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| self.findings_list(ui))
                    .inner
            })
            .inner;
        CentralPanel::default().show(ui, |ui| changed |= self.file_view(ui));
        changed |= self.windows(ui);
        action = action.or(self.confirm_dialog(ui));
        if changed {
            self.read_again();
        }
        action.and_then(|action| self.act(action))
    }

    fn header(&mut self, ui: &mut Ui, folder: Option<&CsvFolder>) {
        ui.horizontal_wrapped(|ui| {
            if let Some(folder) = folder {
                ui.weak(folder.name());
                ui.weak("›");
            }
            ui.heading(file_name(&self.path))
                .on_hover_text(self.path.display().to_string());
            ui.separator();
            match self.workspace.project() {
                Some(project) => {
                    ui.label(format!("{} {}", texts().project, project.config().name))
                        .on_hover_text(project.root().display().to_string());
                }
                None => {
                    ui.weak(texts().checks_not_saved)
                        .on_hover_text(texts().no_project_hint);
                }
            }
        });
        self.status.show(ui);
    }

    fn step_bar(&self, in_folder: bool) -> StepBar<Action> {
        let says = &texts().reading;
        let back = match (&self.return_to, in_folder) {
            (Some(_), _) => StepMove::new(says.back_to_columns, Action::Back),
            (None, true) => StepMove::new(texts().back_to_folder, Action::Back),
            (None, false) => StepMove::new(texts().other_file_or_folder, Action::Back)
                .hint(texts().other_file_or_folder_hint),
        };
        let readable = self
            .preview
            .as_ref()
            .is_some_and(|preview| preview.source().is_some());
        let note = if readable || self.background.is_some() {
            self.summary()
        } else {
            says.fix_header_first.to_string()
        };
        StepBar::new(note).back(back).primary(
            StepMove::new(says.read_like_this, Action::Confirm)
                .hint(says.read_like_this_hint)
                .recommended(true)
                .enabled(self.is_settled()),
        )
    }

    /// The reading in a line: encoding, delimiter, header row and rules.
    fn summary(&self) -> String {
        let says = &texts().reading;
        let Some(preview) = &self.preview else {
            return says.reading_file.to_string();
        };
        let dialect = preview.dialect();
        let mut parts = vec![
            dialect.encoding.label().to_string(),
            format!("\"{}\"", dialect.delimiter_label()),
            says.header_row_number
                .fill(&[&self.settings.header_row.to_string()]),
        ];
        let rules = self.rules.iter().filter(|entry| entry.on).count();
        if rules > 0 {
            parts.push(texts().preparation_rules.of(rules));
        }
        parts.join(VALUE_SEPARATOR)
    }

    fn act(&mut self, action: Action) -> Option<Transition> {
        match action {
            Action::Back => Some(match self.return_to.take() {
                Some(file) => Transition::OpenFile(file),
                None => Transition::CloseFile,
            }),
            Action::Confirm => self.confirm(),
            Action::Keep => {
                let change = self.confirming.take().unwrap_or_default();
                self.keep(change)
            }
            Action::CancelConfirming => {
                self.confirming = None;
                None
            }
        }
    }

    /// Asks first when the new reading undoes decisions about columns; otherwise keeps it.
    fn confirm(&mut self) -> Option<Transition> {
        if !self.is_settled() {
            return None;
        }
        let change = self.status.report(self.change_on_confirming())?;
        if change.is_empty() {
            self.keep(change)
        } else {
            self.confirming = Some(change);
            None
        }
    }

    /// The decided columns the reading set here sends back to be checked again.
    fn change_on_confirming(&self) -> anyhow::Result<ReadingChange> {
        let reading = self.reading();
        if let Some(file) = &self.return_to
            && self.workspace.project().is_none()
        {
            if *file.reading() == reading {
                return Ok(ReadingChange::default());
            }
            return Ok(ReadingChange::of_all(file.decided_columns()));
        }
        let source = self.source()?;
        Ok(self.workspace.reading_change(&self.path, source)?)
    }

    fn source(&self) -> anyhow::Result<&splitter_core::CsvSource> {
        self.preview
            .as_ref()
            .and_then(|preview| preview.source())
            .ok_or_else(|| anyhow::anyhow!(texts().reading.fix_header_first))
    }

    /// Keeps the reading and continues to the columns, read the new way.
    fn keep(&mut self, change: ReadingChange) -> Option<Transition> {
        let reading = self.reading();
        if let Some(file) = self.return_to.take() {
            if *file.reading() == reading {
                return Some(Transition::OpenFile(file));
            }
            self.return_to = Some(file);
        }
        let kept = match self.workspace.project() {
            Some(_) => self
                .source()
                .and_then(|source| Ok(self.workspace.confirm_reading(&self.path, source)?))
                .map(|_| ()),
            None => {
                SessionReadings::keep(&self.path, reading);
                Ok(())
            }
        };
        self.status.report(kept)?;
        let opened = OpenedCsv::open(&self.path).and_then(|mut opened| {
            opened.reading_change = change;
            FileScreen::opened(opened)
        });
        self.status
            .report(opened)
            .map(|screen| Transition::OpenFile(Box::new(screen)))
    }
}

impl ReadingScreen {
    /// The reading settings and the preparation rules; true when one of them changed.
    fn settings_and_rules(&mut self, ui: &mut Ui) -> bool {
        let says = &texts().reading;
        ui.heading(says.settings_title);
        let mut changed = self.settings_form(ui, says);
        ui.add_space(Self::SECTION_SPACING);
        ui.separator();
        ui.heading(says.preparation_title)
            .on_hover_text(says.preparation_hint);
        changed |= self.rule_list(ui, says);
        changed
    }

    fn settings_form(&mut self, ui: &mut Ui, says: &ReadingTexts) -> bool {
        let before = self.settings.clone();
        let detected = self.preview.as_ref().map(|preview| preview.dialect());
        Grid::new("reading_form")
            .num_columns(2)
            .spacing(Self::FORM_SPACING)
            .show(ui, |ui| {
                ui.label(says.encoding);
                self.encoding_choice(ui, says, detected);
                ui.end_row();
                ui.label(says.delimiter);
                self.delimiter_choice(ui, says);
                ui.end_row();
                ui.label(says.header_row)
                    .on_hover_text(says.header_row_hint);
                self.header_row_choice(ui);
                ui.end_row();
                ui.label(texts().key_column)
                    .on_hover_text(texts().key_column_hint);
                self.key_column_choice(ui);
                ui.end_row();
            });
        ui.checkbox(
            &mut self.settings.quotes_mark_fields,
            says.quotes_mark_fields,
        )
        .on_hover_text(says.quotes_mark_fields_hint);
        ui.checkbox(
            &mut self.settings.leave_out_empty_rows,
            says.leave_out_empty_rows,
        )
        .on_hover_text(says.leave_out_hint);
        ui.checkbox(
            &mut self.settings.leave_out_unnamed_empty_columns,
            says.leave_out_unnamed_columns,
        )
        .on_hover_text(says.leave_out_hint);
        ui.checkbox(
            &mut self.settings.leave_out_rows_with_extra_fields,
            says.leave_out_extra_fields,
        )
        .on_hover_text(says.leave_out_extra_fields_hint);
        self.settings != before
    }

    fn key_column_choice(&mut self, ui: &mut Ui) {
        let headers = self
            .preview
            .as_ref()
            .and_then(|preview| preview.source())
            .map(|source| source.headers().to_vec())
            .unwrap_or_default();
        let key = &mut self.settings.key_column;
        let selected = key.clone().unwrap_or(texts().no_key_column.to_string());
        ComboBox::from_id_salt("key_column")
            .selected_text(selected)
            .width(Self::COMBO_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(key, None, texts().no_key_column);
                for header in headers {
                    ui.selectable_value(key, Some(header.clone()), header);
                }
            });
    }

    fn encoding_choice(&mut self, ui: &mut Ui, says: &ReadingTexts, detected: Option<CsvDialect>) {
        let detected_label = detected.map_or_else(String::new, |dialect| {
            says.detected.fill(&[&dialect.encoding.label()])
        });
        let selected = self
            .settings
            .encoding
            .map_or(detected_label.clone(), |encoding| {
                encoding.label().to_string()
            });
        ComboBox::from_id_salt("encoding")
            .selected_text(selected)
            .width(Self::COMBO_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.settings.encoding, None, detected_label);
                for encoding in TextEncoding::ALL {
                    ui.selectable_value(
                        &mut self.settings.encoding,
                        Some(encoding),
                        encoding.label(),
                    );
                }
            });
    }

    fn delimiter_choice(&mut self, ui: &mut Ui, says: &ReadingTexts) {
        let found_label = self.preview.as_ref().map_or_else(String::new, |preview| {
            let name = says.delimiter_name(preview.dialect().delimiter);
            match preview.delimiter_origin() {
                DelimiterOrigin::Assumed => says.assumed.fill(&[&name]),
                DelimiterOrigin::Detected | DelimiterOrigin::Chosen => says.detected.fill(&[&name]),
            }
        });
        let selected = self
            .settings
            .delimiter
            .map_or(found_label.clone(), |delimiter| {
                says.delimiter_name(delimiter.byte())
            });
        ComboBox::from_id_salt("delimiter")
            .selected_text(selected)
            .width(Self::COMBO_WIDTH)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.settings.delimiter, None, found_label);
                for byte in CsvDialect::CANDIDATE_DELIMITERS {
                    if let Ok(delimiter) = Delimiter::try_from(byte) {
                        ui.selectable_value(
                            &mut self.settings.delimiter,
                            Some(delimiter),
                            says.delimiter_name(byte),
                        );
                    }
                }
            });
    }

    fn header_row_choice(&mut self, ui: &mut Ui) {
        let rows = self.preview.as_ref().map_or(0, |preview| preview.rows());
        let row = self.settings.header_row;
        ui.horizontal(|ui| {
            let earlier = ui
                .add_enabled(
                    !row.is_first(),
                    eframe::egui::Button::new(Self::EARLIER_ROW),
                )
                .clicked();
            ui.strong(row.to_string());
            let later = ui
                .add_enabled(
                    row.index() + 1 < rows,
                    eframe::egui::Button::new(Self::LATER_ROW),
                )
                .clicked();
            if earlier && let Some(previous) = row.previous() {
                self.settings.header_row = previous;
            }
            if later {
                self.settings.header_row = RowNumber::at_index(row.index() + 1);
            }
        });
    }

    fn rule_list(&mut self, ui: &mut Ui, says: &ReadingTexts) -> bool {
        if self.rules.is_empty() {
            ui.weak(says.no_rules);
        }
        let mut changed = false;
        let mut moved = None;
        let mut removed = None;
        let mut running = 0;
        let last = self.rules.len().saturating_sub(1);
        for (index, entry) in self.rules.iter_mut().enumerate() {
            let count = entry
                .on
                .then(|| {
                    running += 1;
                    self.findings
                        .as_ref()
                        .and_then(|findings| findings.cells_changed_by(running - 1))
                })
                .flatten();
            ui.horizontal(|ui| {
                changed |= ui
                    .checkbox(&mut entry.on, format!("{}", index + 1))
                    .on_hover_text(says.rule_switch_hint)
                    .changed();
                let text = RichText::new(says.operation(&entry.rule.op));
                ui.label(if entry.on { text } else { text.weak() });
            });
            ui.horizontal(|ui| {
                ui.weak(says.scope(&entry.rule.scope));
                if let Some(count) = count {
                    ui.weak(VALUE_SEPARATOR.trim());
                    ui.weak(says.cells_changed.of(count));
                }
            });
            ui.horizontal(|ui| {
                if ui.small_button(says.edit_rule).clicked() {
                    self.editor = Some(RuleEditor::editing(index, &entry.rule));
                }
                if ui
                    .add_enabled(
                        index > 0,
                        eframe::egui::Button::new(Self::RUN_EARLIER).small(),
                    )
                    .on_hover_text(says.move_rule_up)
                    .clicked()
                {
                    moved = Some((index, index - 1));
                }
                if ui
                    .add_enabled(
                        index < last,
                        eframe::egui::Button::new(Self::RUN_LATER).small(),
                    )
                    .on_hover_text(says.move_rule_down)
                    .clicked()
                {
                    moved = Some((index, index + 1));
                }
                if ui
                    .small_button(Self::REMOVE)
                    .on_hover_text(says.remove_rule)
                    .clicked()
                {
                    removed = Some(index);
                }
            });
            ui.add_space(Self::SECTION_SPACING / 2.0);
        }
        if let Some((from, to)) = moved {
            self.rules.swap(from, to);
            changed = true;
        }
        if let Some(index) = removed {
            self.rules.remove(index);
            changed = true;
        }
        changed | self.rule_buttons(ui, says)
    }

    fn rule_buttons(&mut self, ui: &mut Ui, says: &ReadingTexts) -> bool {
        let mut added = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(says.add_rule)
                .on_hover_text(says.add_rule_hint)
                .clicked()
            {
                self.editor = Some(RuleEditor::new());
            }
            ui.menu_button(says.ready_made, |ui| {
                for op in NormalizeOp::READY_MADE {
                    if ui.button(says.operation(&op)).clicked() {
                        added = Some(op);
                    }
                }
            })
            .response
            .on_hover_text(says.ready_made_hint);
            if ui
                .add_enabled(
                    self.findings.is_some(),
                    eframe::egui::Button::new(says.characters_button),
                )
                .on_hover_text(says.characters_hint)
                .clicked()
            {
                self.characters_open = true;
            }
        });
        let Some(op) = added else {
            return false;
        };
        self.add_rule(PreparationRule::for_all_columns(op));
        true
    }

    fn add_rule(&mut self, rule: PreparationRule) {
        self.rules.push(RuleEntry { rule, on: true });
    }

    /// The problem with the header first, then what looks off; true when a fix changed the
    /// reading.
    fn findings_list(&mut self, ui: &mut Ui) -> bool {
        let says = &texts().reading;
        ui.heading(says.findings_title);
        let mut changed = self.header_problem(ui);
        match self.doubt {
            Some(ReadingDoubt::DoesNotFit) => {
                ui.colored_label(ui.visuals().warn_fg_color, says.does_not_fit);
            }
            Some(ReadingDoubt::OtherColumns) => {
                ui.colored_label(ui.visuals().warn_fg_color, says.other_columns);
            }
            Some(ReadingDoubt::NotConfirmed) | None => {}
        }
        let Some(findings) = &self.findings else {
            if self.background.is_some() {
                ui.spinner();
            }
            return changed;
        };
        if findings.findings.is_empty()
            && self.preview.as_ref().is_some_and(|p| p.problem().is_none())
        {
            ui.weak(says.nothing_looks_off);
        }
        let mut remedy = None;
        let mut shown = None;
        for finding in &findings.findings {
            ui.horizontal_wrapped(|ui| {
                let text = says.finding(finding);
                let colour = if finding.kind.needs_a_look() {
                    ui.visuals().warn_fg_color
                } else {
                    ui.visuals().text_color()
                };
                ui.colored_label(colour, &text)
                    .on_hover_text(finding.rows.examples.join(VALUE_SEPARATOR));
                if !finding.data_rows.is_empty()
                    && ui
                        .small_button(says.show)
                        .on_hover_text(says.show_hint)
                        .clicked()
                {
                    shown = Some((text, finding.data_rows.clone()));
                }
                if let Some(fix) = &finding.remedy
                    && ui.button(says.remedy(fix)).clicked()
                {
                    remedy = Some(fix.clone());
                }
                if let Some(advice) = says.advice(&finding.kind) {
                    ui.weak(advice);
                }
            });
        }
        if let (Some((label, data_rows)), Some(preview)) = (shown, &self.preview) {
            let rows = data_rows
                .into_iter()
                .map(|data_row| preview.row_of_data_row(data_row))
                .collect();
            self.grid.show_only(label, rows);
        }
        if let Some(remedy) = remedy {
            self.apply(&remedy);
            changed = true;
        }
        changed
    }

    /// The header does not read: the problem and the fixes that read it another way.
    fn header_problem(&mut self, ui: &mut Ui) -> bool {
        let Some(problem) = self.preview.as_ref().and_then(|preview| preview.problem()) else {
            return false;
        };
        let mut chosen = None;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                ui.visuals().error_fg_color,
                texts().problems.describe(problem),
            );
            for fix in &problem.fixes {
                let reads_again = matches!(fix, Fix::ReadRepaired | Fix::ReadFromHeaderRow(_));
                if reads_again && ui.button(texts().problems.button(*fix)).clicked() {
                    chosen = Some(*fix);
                }
            }
        });
        match chosen {
            Some(Fix::ReadRepaired) => {
                self.settings.encoding = Some(TextEncoding::Utf8Twice);
                true
            }
            Some(Fix::ReadFromHeaderRow(row)) => {
                self.settings.header_row = row;
                true
            }
            _ => false,
        }
    }

    fn apply(&mut self, remedy: &Remedy) {
        match remedy {
            Remedy::Rule(op) => self.add_rule(PreparationRule::for_all_columns(op.clone())),
            other => {
                self.settings = other.applied_to(self.settings.clone());
            }
        }
    }

    /// The file as read in the centre; true when a row was chosen as the header.
    fn file_view(&mut self, ui: &mut Ui) -> bool {
        let Some(preview) = self.preview.clone() else {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(texts().reading.reading_file);
            });
            return false;
        };
        FilePreview::title(ui, &preview, self.background.is_some());
        let source = PreviewSource {
            preview: &preview,
            changed: self.findings.as_ref().map(|findings| &findings.changed),
            candidate: self.editor.as_ref().and_then(RuleEditor::candidate),
        };
        let Some(row) = self.grid.show(ui, &source) else {
            return false;
        };
        self.settings.header_row = RowNumber::at_index(row);
        true
    }

    /// The rule editor and the character list; true when a rule was added or changed.
    fn windows(&mut self, ui: &mut Ui) -> bool {
        let context = ui.ctx().clone();
        if self.characters_open
            && let Some(findings) = &self.findings
            && let Some(character) =
                CharacterList::show(&context, &mut self.characters_open, &findings.characters)
        {
            self.characters_open = false;
            self.editor = Some(RuleEditor::replacing(character));
        }
        let columns: Vec<String> = self
            .preview
            .as_ref()
            .map(|preview| preview.headers().to_vec())
            .unwrap_or_default();
        let outcome = self
            .editor
            .as_mut()
            .and_then(|editor| editor.show(&context, &columns, self.preview.as_ref()));
        match outcome {
            None => false,
            Some(EditorOutcome::Cancelled) => {
                self.editor = None;
                false
            }
            Some(EditorOutcome::Done(rule, editing)) => {
                self.editor = None;
                match editing.and_then(|index| self.rules.get_mut(index)) {
                    Some(entry) => entry.rule = rule,
                    None => self.add_rule(rule),
                }
                true
            }
        }
    }

    /// Names the columns whose decisions the new reading undoes, before anything changes.
    fn confirm_dialog(&self, ui: &mut Ui) -> Option<Action> {
        let change = self.confirming.as_ref()?;
        let says = &texts().reading;
        let listed = |columns: &[String]| {
            let names: Vec<&str> = columns.iter().map(String::as_str).collect();
            columns_listed(&names)
        };
        Modal::new(Id::unique("reading_change"))
            .show(ui.ctx(), |ui| {
                ui.heading(says.change_dialog_title);
                if !change.changed.is_empty() {
                    ui.label(says.change_dialog_changed);
                    ui.strong(listed(&change.changed))
                        .on_hover_text(change.changed.join("\n"));
                }
                if !change.gone.is_empty() {
                    ui.label(says.change_dialog_gone);
                    ui.strong(listed(&change.gone))
                        .on_hover_text(change.gone.join("\n"));
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let confirmed = ui
                        .add(crate::widgets::primary_button(ui, says.confirm))
                        .clicked();
                    let cancelled = ui.button(says.cancel).clicked();
                    if confirmed {
                        Some(Action::Keep)
                    } else {
                        cancelled.then_some(Action::CancelConfirming)
                    }
                })
                .inner
            })
            .inner
    }
}
