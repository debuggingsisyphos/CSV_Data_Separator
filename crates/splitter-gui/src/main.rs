#![windows_subsystem = "windows"]

mod app;
mod appearance;
mod background;
mod column_browser;
mod column_inspection;
mod column_page;
mod crash;
mod decision_bar;
mod file_checks;
mod file_dialog;
mod file_preview;
mod file_screen;
mod folder_screen;
mod graphics;
mod language;
mod notices;
mod opened_csv;
mod pages;
mod profile_view;
mod proposal_view;
mod reading_screen;
mod recipe_choice;
mod regex_field;
mod regex_outline;
mod review;
mod rule_editor;
mod settings;
mod start;
mod suggestion_panel;
mod table_sort;
mod todo_list;
mod tutorial;
mod widgets;

use app::{LaunchOptions, SplitterApp};
use crash::Crash;
use file_dialog::DialogFailures;
use language::Language;
use settings::Settings;

fn main() -> eframe::Result {
    DialogFailures::listen();
    Crash::listen();
    Settings::load()
        .language()
        .or_else(Language::of_system)
        .unwrap_or(Language::FALLBACK)
        .select();
    let launch = LaunchOptions::read();
    if let Ok(LaunchOptions {
        language: Some(language),
        ..
    }) = &launch
    {
        language.select();
    }
    eframe::run_native(
        language::WINDOW_TITLE,
        SplitterApp::window_options(),
        Box::new(|creation| Ok(Box::new(SplitterApp::new(&creation.egui_ctx, launch)))),
    )
}
