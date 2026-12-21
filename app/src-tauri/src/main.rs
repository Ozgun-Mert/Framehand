// No console window for the app on Windows. The `mcp` mode still talks over
// the pipes its parent gives it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    framehand_app::run();
}
