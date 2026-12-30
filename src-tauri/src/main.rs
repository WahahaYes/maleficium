// Release builds on Windows open no console window beside the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    mfw_cli::run(std::env::args_os().skip(1).collect(), maleficium_lib::run)
}
