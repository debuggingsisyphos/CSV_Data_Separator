#![windows_subsystem = "windows"]

mod app;
mod decision_bar;
mod graphics;
mod messages;
mod pages;
mod proposal_view;
mod review;
mod setup;
mod start;
mod todo_list;
mod tutorial;
mod widgets;

use app::{LaunchOptions, SplitterApp};

fn main() -> eframe::Result {
    let launch = LaunchOptions::read();
    eframe::run_native(
        messages::WINDOW_TITLE,
        SplitterApp::window_options(),
        Box::new(|creation| Ok(Box::new(SplitterApp::new(&creation.egui_ctx, launch)))),
    )
}
