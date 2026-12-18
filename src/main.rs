#![windows_subsystem = "windows"]
use yamusicbinder::{hotkeys, player, settings};

fn main() {
    if let Err(message) = app::run() {
        platform::alert(&message);
    }
}

mod app;
mod platform;
mod ui;
mod update;
