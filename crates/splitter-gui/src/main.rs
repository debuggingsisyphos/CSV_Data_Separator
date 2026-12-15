#![windows_subsystem = "windows"]

mod app;
mod charts;
mod decision_bar;
mod dialogs;
mod messages;
mod proposal_view;
mod review;
mod start;
mod widgets;

use app::SplitterApp;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let csv = std::env::args_os().nth(1).map(PathBuf::from);
    eframe::run_native(
        messages::WINDOW_TITLE,
        SplitterApp::window_options(),
        Box::new(|_| Ok(Box::new(SplitterApp::new(csv)))),
    )
}
