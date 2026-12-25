// Release builds on Windows open no console window beside the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    let window = mfw_cli::Entry::App(maleficium_lib::run);
    mfw_cli::run(std::env::args_os().skip(1).collect(), window)
}
