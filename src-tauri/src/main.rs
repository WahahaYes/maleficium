// Release builds on Windows open no console window beside the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

fn main() -> anyhow::Result<ExitCode> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.first() {
        None => {
            maleficium_lib::run()?;
            Ok(ExitCode::SUCCESS)
        }
        // `--mcp`, `export`, `--version`, `--help` and usage errors.
        Some(_) => Ok(mfw_cli::run(args, mfw_cli::Entry::App)),
    }
}
