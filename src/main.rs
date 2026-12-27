#![cfg_attr(not(test), windows_subsystem = "windows")]

mod action;
mod actions;
mod app;
mod autostart;
mod clipboard;
mod config;
mod gesture;
mod gesture_lifecycle;
mod gesture_session;
mod history_loader;
mod hook;
mod logging;
mod raw_mouse;
mod resources;
mod self_test;
mod stats;
mod storage;
mod tray;
mod ui;
mod window_rules;

fn main() {
    if std::env::args_os().any(|argument| argument == "--self-test") {
        if let Err(error) = self_test::run() {
            eprintln!("Xmouse self-test failed: {error:#}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(result) = autostart::handle_helper_command() {
        if let Err(error) = result {
            autostart::record_helper_error(&format!("{error:#}"));
            std::process::exit(1);
        }
        std::process::exit(0);
    }
    if let Err(error) = app::run() {
        logging::error("启动", &error);
        app::fatal_error(&format!("{error:#}"));
    }
}
