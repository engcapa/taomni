#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(all(test, windows))]
#[path = "../../src-tauri/src/windows_update_relaunch.rs"]
mod windows_update_relaunch;

fn main() {}
