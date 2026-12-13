// Dirt Town Sync: the window. Talks to a `dts_api::Backend` through Tauri commands.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend;
mod commands;
mod mock;
mod shell;
mod updates;

fn main() {
    shell::run();
}
