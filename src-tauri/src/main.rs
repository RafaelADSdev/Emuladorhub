#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod archive;
mod azahar_library;
mod catalog;
mod download;
mod hub;
mod install;
mod library;
mod native;
mod switch_addons;
mod switch_packages;

fn main() {
    if !native::webview2_available() {
        native::show_webview2_help();
        return;
    }
    if let Err(error) = hub::run() {
        native::show_error(&format!("{error:#}"));
    }
}
