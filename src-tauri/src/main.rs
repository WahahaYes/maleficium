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
        // `maleficium --render-posters <root>`: headless poster renders over
        // stdin/stdout, no editor window (see `render_posters`).
        Some(a) if a == "--render-posters" => {
            let root = args.get(1).ok_or_else(|| {
                anyhow::anyhow!("usage: maleficium --render-posters <project root>")
            })?;
            std::process::exit(maleficium_lib::render_posters(&root.to_string_lossy())?);
        }
        // `--mcp`, `export`, `--version`, `--help` and usage errors.
        Some(_) => Ok(mfw_cli::run(args, mfw_cli::Entry::App)),
    }
}
