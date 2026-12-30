#![windows_subsystem = "windows"]
mod api;
mod browser;
mod launch;
mod store;
mod theme;
mod ui;
mod update;
type Result<T> = std::result::Result<T, String>;
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
mod app;
mod control;
fn main() {
    if let Err(error) = app::run() {
        ui::Window(std::ptr::null_mut()).info(&error);
        std::process::exit(1)
    }
}
