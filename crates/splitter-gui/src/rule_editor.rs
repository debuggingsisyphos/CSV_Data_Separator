use crate::language::{ReadingTexts, columns_listed, is_unseen, texts, visible};
use crate::opened_csv::OpenedCsv;
use crate::widgets::{VALUE_SEPARATOR, primary_button};
use eframe::egui::{
    Align2, CollapsingHeader, Context, Grid, Response, RichText, ScrollArea, TextEdit, Ui, Vec2,
    Window,
};
use splitter_core::{
    CharacterCount, CharacterInventory, ColumnScope, NormalizeOp, Preparation, PreparationRule,
    ReadingPreview,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// What the rule does: text or a pattern to replace, written in the editor, or an operation
/// that has nothing to fill in, whose columns alone can be changed.
#[derive(Clone, PartialEq)]
enum RuleAction {
    Replacing {
        replace: String,
        with: String,
        regex: bool,
        whole_cell: bool,
    },
    Fixed(NormalizeOp),
}

impl RuleAction {
    fn replacing(replace: String) -> Self {
        Self::Replacing {
            replace,
            with: String::new(),
            regex: false,
            whole_cell: false,
        }
    }

    fn of(op: &NormalizeOp) -> Self {
        match op {
            NormalizeOp::Replace {
                from,
                to,
                whole_cell,
            } => Self::Replacing {
                replace: from.clone(),
                with: to.clone(),
                regex: false,
                whole_cell: *whole_cell,
            },
            NormalizeOp::RegexReplace {
                pattern,
                with,
                whole_cell,
            } => Self::Replacing {
                replace: pattern.clone(),
                with: with.clone(),
                regex: true,
                whole_cell: *whole_cell,
            },
            other => Self::Fixed(other.clone()),
        }
    }

    /// The operation, once there is something to replace.
    fn op(&self) -> Option<NormalizeOp> {
        match self {
            Self::Replacing { replace, .. } if replace.is_empty() => None,
            Self::Replacing {
                replace,
                with,
                regex: false,
                whole_cell,
            } => Some(NormalizeOp::Replace {
                from: replace.clone(),
                to: with.clone(),
                whole_cell: *whole_cell,
            }),
            Self::Replacing {
                replace,
                with,
                regex: true,
                whole_cell,
            } => Some(NormalizeOp::RegexReplace {
                pattern: replace.clone(),
                with: with.clone(),
                whole_cell: *whole_cell,
            }),
            Self::Fixed(op) => Some(op.clone()),
        }
    }
}

/// How many cells of each column the operation changes in all columns, counted on a thread of its
/// own so that typing stays quick on a large file. A count starts once typing pauses, and a newer
/// count stops the older one. The scope does not take part: excepting a column needs no new count.
struct ColumnCounts {
    op: Option<NormalizeOp>,
    changed_at: Instant,
    started: bool,
    counts: Option<BTreeMap<String, usize>>,
    arriving: Option<Receiver<BTreeMap<String, usize>>>,
    wanted: Arc<AtomicBool>,
}

impl ColumnCounts {
    const TYPING_PAUSE: Duration = Duration::from_millis(300);

    fn new() -> Self {
        Self {
            op: None,
            changed_at: Instant::now(),
            started: false,
            counts: None,
            arriving: None,
            wanted: Arc::new(AtomicBool::new(false)),
        }
    }

    fn follow(&mut self, op: Option<NormalizeOp>, preview: Option<&Arc<ReadingPreview>>) {
        if let Some(arriving) = &self.arriving
            && let Some(counts) = arriving.try_iter().last()
        {
            self.counts = Some(counts);
            self.arriving = None;
        }
        if op != self.op {
            self.stop();
            self.op = op;
            self.changed_at = Instant::now();
            self.started = false;
            self.counts = None;
        }
        if !self.started && self.changed_at.elapsed() >= Self::TYPING_PAUSE {
            self.started = true;
            self.start(preview);
        }
    }

    /// Whether a count is waited for or running; the window looks again until it arrives.
    fn is_pending(&self) -> bool {
        self.op.is_some() && (!self.started || self.arriving.is_some())
    }

    fn stop(&mut self) {
        self.wanted.store(false, Ordering::Relaxed);
        self.arriving = None;
    }

    fn start(&mut self, preview: Option<&Arc<ReadingPreview>>) {
        let (Some(op), Some(preview)) = (
            self.op.clone(),
            preview.filter(|preview| preview.source().is_some()),
        ) else {
            return;
        };
        let (sender, receiver) = channel();
        let preview = Arc::clone(preview);
        let wanted = Arc::new(AtomicBool::new(true));
        self.wanted = Arc::clone(&wanted);
        std::thread::spawn(move || {
            let rule = PreparationRule::for_all_columns(op);
            let still_wanted = || wanted.load(Ordering::Relaxed);
            if let Some(Ok(Some(counts))) = preview
                .source()
                .map(|source| source.cells_changed_while(&rule, still_wanted))
            {
                let _ = sender.send(counts);
            }
        });
        self.arriving = Some(receiver);
    }

    fn of(&self, column: &str) -> usize {
        self.counts
            .as_ref()
            .and_then(|counts| counts.get(column).copied())
            .unwrap_or_default()
    }

    /// The one column the operation changes, when it changes exactly one.
    fn single_column(&self) -> Option<&String> {
        let counts = self.counts.as_ref()?;
        let mut changed = counts.iter().filter(|(_, count)| **count > 0);
        let (column, _) = changed.next()?;
        changed.next().is_none().then_some(column)
    }
}

/// The rule editor opened from a later step for one column, with the file as read, so that it
/// counts what the rule would change in every column.
pub struct ColumnPreparation {
    editor: RuleEditor,
    preview: Option<Arc<ReadingPreview>>,
    columns: Vec<String>,
}

impl ColumnPreparation {
    pub fn open(opened: &OpenedCsv, column: &str) -> Self {
        let preferred = opened.workspace.config().locale.preferred_delimiter();
        let preview = ReadingPreview::read(&opened.path, preferred, opened.source.reading())
            .ok()
            .map(Arc::new);
        Self {
            editor: RuleEditor::for_column(column),
            preview,
            columns: opened.source.headers().to_vec(),
        }
    }

    pub fn show(&mut self, context: &Context) -> Option<EditorOutcome> {
        self.editor
            .show(context, &self.columns, self.preview.as_ref())
    }
}

/// What the person did in the rule editor.
pub enum EditorOutcome {
    Cancelled,
    /// The rule to add, or to put in place of the rule at the index it was opened for.
    Done(PreparationRule, Option<usize>),
}

/// The editor of one preparation rule. While it is open, the preview marks what the rule would
/// change and the counts per column follow every keystroke; the rule changes nothing until it is
/// added.
pub struct RuleEditor {
    action: RuleAction,
    scope: ColumnScope,
    editing: Option<usize>,
    candidate: Result<Option<Preparation>, String>,
    compiled_for: Option<PreparationRule>,
    counts: ColumnCounts,
    focus_on_open: bool,
}

impl RuleEditor {
    const WIDTH: f32 = 560.0;
    const TEXT_WIDTH: f32 = 180.0;
    const BOTTOM_OFFSET: Vec2 = Vec2::new(0.0, -64.0);
    const FORM_SPACING: [f32; 2] = [12.0, 8.0];
    const EXCEPT_MARK: &'static str = "×";
    const INCLUDE_MARK: &'static str = "+";

    pub fn new() -> Self {
        Self::with(
            RuleAction::replacing(String::new()),
            ColumnScope::all(),
            None,
        )
    }

    /// The editor with a character to replace filled in, such as one chosen in the list.
    pub fn replacing(character: char) -> Self {
        Self::with(
            RuleAction::replacing(character.to_string()),
            ColumnScope::all(),
            None,
        )
    }

    /// The editor for a rule that changes only this column, as opened from a later step.
    pub fn for_column(column: &str) -> Self {
        Self::with(
            RuleAction::replacing(String::new()),
            ColumnScope::Columns(vec![column.to_string()]),
            None,
        )
    }

    /// The editor for the rule at this index of the list.
    pub fn editing(index: usize, rule: &PreparationRule) -> Self {
        Self::with(RuleAction::of(&rule.op), rule.scope.clone(), Some(index))
    }

    fn with(action: RuleAction, scope: ColumnScope, editing: Option<usize>) -> Self {
        Self {
            action,
            scope,
            editing,
            candidate: Ok(None),
            compiled_for: None,
            counts: ColumnCounts::new(),
            focus_on_open: true,
        }
    }

    /// The rule as written so far.
    fn rule(&self) -> Option<PreparationRule> {
        Some(PreparationRule {
            op: self.action.op()?,
            scope: self.scope.clone(),
        })
    }

    /// The rule as written, compiled for the file's columns, for the preview to mark what it
    /// would change.
    pub fn candidate(&self) -> Option<&Preparation> {
        self.candidate.as_ref().ok()?.as_ref()
    }

    /// Follows the rule as it is written: compiles it and counts what it changes.
    fn follow(&mut self, columns: &[String], preview: Option<&Arc<ReadingPreview>>) {
        let rule = self.rule();
        if rule != self.compiled_for {
            self.candidate = match &rule {
                Some(rule) => Preparation::for_columns(std::slice::from_ref(rule), columns)
                    .map(Some)
                    .map_err(|error| error.to_string()),
                None => Ok(None),
            };
            self.compiled_for = rule;
        }
        let compiles = self.candidate.is_ok();
        self.counts
            .follow(self.action.op().filter(|_| compiles), preview);
    }

    pub fn show(
        &mut self,
        context: &Context,
        columns: &[String],
        preview: Option<&Arc<ReadingPreview>>,
    ) -> Option<EditorOutcome> {
        self.follow(columns, preview);
        if self.counts.is_pending() {
            context.request_repaint_after(ColumnCounts::TYPING_PAUSE);
        }
        let says = &texts().reading;
        Window::new(says.rule_title)
            .collapsible(false)
            .resizable(false)
            .default_width(Self::WIDTH)
            .pivot(Align2::CENTER_BOTTOM)
            .default_pos(context.content_rect().center_bottom() + Self::BOTTOM_OFFSET)
            .show(context, |ui| self.form(ui, says, columns))
            .and_then(|shown| shown.inner)
            .flatten()
    }

    fn form(
        &mut self,
        ui: &mut Ui,
        says: &ReadingTexts,
        columns: &[String],
    ) -> Option<EditorOutcome> {
        Grid::new("rule_form")
            .num_columns(2)
            .spacing(Self::FORM_SPACING)
            .show(ui, |ui| {
                self.action_row(ui, says);
                ui.label(says.columns);
                self.scope_choice(ui, says, columns);
                ui.end_row();
                ui.label(says.changes);
                self.counts_row(ui, says, columns);
                ui.end_row();
            });
        if let Err(error) = &self.candidate {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        self.single_column_offer(ui, says);
        ui.separator();
        ui.horizontal(|ui| {
            let rule = self.rule().filter(|_| self.candidate.is_ok());
            let label = if self.editing.is_some() {
                says.save
            } else {
                says.add
            };
            let done = ui
                .add_enabled(rule.is_some(), primary_button(ui, label))
                .on_disabled_hover_text(says.nothing_to_replace)
                .clicked();
            let cancelled = ui.button(says.cancel).clicked();
            match rule {
                Some(rule) if done => Some(EditorOutcome::Done(rule, self.editing)),
                _ => cancelled.then_some(EditorOutcome::Cancelled),
            }
        })
        .inner
    }

    fn action_row(&mut self, ui: &mut Ui, says: &ReadingTexts) {
        match &mut self.action {
            RuleAction::Replacing {
                replace,
                with,
                regex,
                whole_cell,
            } => {
                ui.label(says.replace);
                ui.horizontal(|ui| {
                    let replace_is_given = !replace.is_empty();
                    let replace_field =
                        ui.add(TextEdit::singleline(replace).desired_width(Self::TEXT_WIDTH));
                    ui.label(says.with);
                    let with_field =
                        ui.add(TextEdit::singleline(with).desired_width(Self::TEXT_WIDTH));
                    let first_open_field = if replace_is_given {
                        with_field
                    } else {
                        replace_field
                    };
                    focus_once_opened(ui, &mut self.focus_on_open, &first_open_field);
                    ui.checkbox(regex, says.regex)
                        .on_hover_text(says.regex_hint);
                    ui.checkbox(whole_cell, says.whole_cells)
                        .on_hover_text(says.whole_cells_hint);
                });
                ui.end_row();
                if !replace.is_empty() && replace.chars().any(is_unseen) {
                    ui.label("");
                    ui.weak(visible(replace));
                    ui.end_row();
                }
            }
            RuleAction::Fixed(op) => {
                ui.label(says.rule_title);
                ui.strong(says.operation(op));
                ui.end_row();
            }
        }
    }

    fn scope_choice(&mut self, ui: &mut Ui, says: &ReadingTexts, columns: &[String]) {
        ui.horizontal(|ui| {
            let is_all = matches!(self.scope, ColumnScope::AllColumns { .. });
            if ui.radio(is_all, says.all_columns_choice).clicked() && !is_all {
                self.scope = ColumnScope::all();
            }
            if ui.radio(!is_all, says.only_these_columns).clicked() && is_all {
                self.scope = ColumnScope::Columns(self.changed_columns(columns));
            }
        });
    }

    /// The columns the rule changes, or all of them before the counts arrive.
    fn changed_columns(&self, columns: &[String]) -> Vec<String> {
        let changed: Vec<String> = columns
            .iter()
            .filter(|column| self.counts.of(column) > 0)
            .cloned()
            .collect();
        if changed.is_empty() {
            columns.to_vec()
        } else {
            changed
        }
    }

    fn counts_row(&mut self, ui: &mut Ui, says: &ReadingTexts, columns: &[String]) {
        ui.horizontal_wrapped(|ui| {
            if self.counts.is_pending() {
                ui.spinner();
            }
            for (index, column) in columns.iter().enumerate() {
                if index > 0 {
                    ui.weak(VALUE_SEPARATOR.trim());
                }
                let count = self.counts.of(column);
                let applies = self.scope.applies_to(column);
                let text = format!("{column} {count}");
                let text = match (applies, count) {
                    (false, _) => RichText::new(text).weak().strikethrough(),
                    (true, 0) => RichText::new(text).weak(),
                    (true, _) => RichText::new(text),
                };
                ui.label(text);
                self.column_switch(ui, says, column, applies);
            }
        });
    }

    /// ✕ next to a column leaves it out; + takes it in again.
    fn column_switch(&mut self, ui: &mut Ui, says: &ReadingTexts, column: &str, applies: bool) {
        let (mark, hint) = if applies {
            (Self::EXCEPT_MARK, says.except_column_hint)
        } else {
            (Self::INCLUDE_MARK, says.include_column_hint)
        };
        if !ui.small_button(mark).on_hover_text(hint).clicked() {
            return;
        }
        match &mut self.scope {
            ColumnScope::AllColumns { except } if applies => except.push(column.to_string()),
            ColumnScope::AllColumns { except } => except.retain(|name| name != column),
            ColumnScope::Columns(names) if applies => names.retain(|name| name != column),
            ColumnScope::Columns(names) => names.push(column.to_string()),
        }
    }

    fn single_column_offer(&mut self, ui: &mut Ui, says: &ReadingTexts) {
        let ColumnScope::AllColumns { except } = &self.scope else {
            return;
        };
        let Some(column) = self.counts.single_column().filter(|_| except.is_empty()) else {
            return;
        };
        let column = column.clone();
        ui.horizontal(|ui| {
            ui.label(says.only_one_column.fill(&[&column]));
            if ui.button(says.only_this_column).clicked() {
                self.scope = ColumnScope::Columns(vec![column]);
            }
        });
    }
}

/// Every unusual character of the file with its code point, how often it occurs and where;
/// letters with accents and of other alphabets folded away.
pub struct CharacterList;

impl CharacterList {
    const MAX_HEIGHT: f32 = 420.0;
    const SPACING: [f32; 2] = [16.0, 6.0];
    const UNSEEN_MARK: char = '·';

    /// Shows the list while `open`; returns a character chosen to replace.
    pub fn show(
        context: &Context,
        open: &mut bool,
        characters: &CharacterInventory,
    ) -> Option<char> {
        let says = &texts().reading;
        Window::new(says.characters_title)
            .open(open)
            .collapsible(false)
            .show(context, |ui| Self::list(ui, says, characters))
            .and_then(|shown| shown.inner)
            .flatten()
    }

    fn list(ui: &mut Ui, says: &ReadingTexts, characters: &CharacterInventory) -> Option<char> {
        let listed = characters.by_frequency();
        if listed.is_empty() {
            ui.weak(says.only_plain_characters);
        }
        let chosen = ScrollArea::vertical()
            .max_height(Self::MAX_HEIGHT)
            .show(ui, |ui| {
                Grid::new("characters")
                    .num_columns(5)
                    .spacing(Self::SPACING)
                    .striped(true)
                    .show(ui, |ui| {
                        listed
                            .iter()
                            .filter_map(|(character, count)| {
                                Self::character_row(ui, says, *character, count)
                            })
                            .last()
                    })
                    .inner
            })
            .inner;
        if !characters.letters.is_empty() {
            let letters: String = characters.letters.keys().collect();
            CollapsingHeader::new(says.letters.fill(&[&letters.chars().count()]))
                .id_salt("letters")
                .default_open(false)
                .show(ui, |ui| ui.label(letters));
        }
        chosen
    }

    fn character_row(
        ui: &mut Ui,
        says: &ReadingTexts,
        character: char,
        count: &CharacterCount,
    ) -> Option<char> {
        let shown = if is_unseen(character) {
            RichText::new(Self::UNSEEN_MARK).color(ui.visuals().warn_fg_color)
        } else {
            RichText::new(character)
        };
        ui.label(shown.monospace());
        ui.weak(CharacterInventory::code_point(character));
        ui.label(texts().number(count.total));
        let columns: Vec<&str> = count.by_column.keys().map(String::as_str).collect();
        ui.label(columns_listed(&columns));
        let chosen = ui.button(says.replace_character).clicked();
        ui.end_row();
        chosen.then_some(character)
    }
}

/// Focuses the field once the click that opened its window is over; that click would otherwise
/// take the focus away again.
fn focus_once_opened(ui: &Ui, pending: &mut bool, field: &Response) {
    if !*pending {
        return;
    }
    let opening_click_is_over = !ui.input(|input| input.pointer.any_click());
    if opening_click_is_over {
        field.request_focus();
        *pending = false;
    } else {
        ui.ctx().request_repaint();
    }
}
