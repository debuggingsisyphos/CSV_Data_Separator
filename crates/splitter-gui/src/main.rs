#![windows_subsystem = "windows"]

mod app;
mod decision_bar;
mod graphics;
mod messages;
mod pages;
mod proposal_view;
mod review;
mod start;
mod todo_list;
mod widgets;

use app::SplitterApp;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let csv = std::env::args_os().nth(1).map(PathBuf::from);
    eframe::run_native(
        messages::WINDOW_TITLE,
        SplitterApp::window_options(),
        Box::new(|creation| Ok(Box::new(SplitterApp::new(&creation.egui_ctx, csv)))),
    )
}
