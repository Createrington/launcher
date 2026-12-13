#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if createrington_launcher_lib::is_asked_for_mcp() {
        createrington_launcher_lib::serve_mcp();
    } else {
        createrington_launcher_lib::run();
    }
}
