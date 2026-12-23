//! `maleficium-cli`: the command-line modes without Tauri or a window.

fn main() -> std::process::ExitCode {
    mfw_cli::run(std::env::args_os().skip(1).collect(), mfw_cli::Entry::Cli)
}
