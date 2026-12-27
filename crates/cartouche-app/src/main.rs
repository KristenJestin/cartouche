// Without it Windows opens a console beside the window. A debug build keeps it, for its messages.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    cartouche_app::run();
}
