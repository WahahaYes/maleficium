//! The command-line modes of `maleficium` and `maleficium-cli`: argv in,
//! exit code out. The app keeps its window and `--render-posters` and hands
//! every other argument list here.

use std::ffi::OsString;
use std::process::ExitCode;

mod export;

/// Which binary called [`run`]: it picks the usage text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// `maleficium`, the desktop app.
    App,
    /// `maleficium-cli`, the command-line binary with no Tauri.
    Cli,
}

/// One line per mode; with no arguments the app opens its window.
const APP_USAGE: &str = "\
usage: maleficium                          open the editor
       maleficium --mcp                    serve MCP over stdio
       maleficium --render-posters <root>  render posters over stdin/stdout
       maleficium export <project-dir> --main <rel-tex> --out <dest> [--single-file] [--deny-warnings]
       maleficium --version                print the version
       maleficium --help                   print this help
";

/// One line per mode.
const CLI_USAGE: &str = "\
usage: maleficium-cli --mcp                    serve MCP over stdio
       maleficium-cli export <project-dir> --main <rel-tex> --out <dest> [--single-file] [--deny-warnings]
       maleficium-cli --version                print the version
       maleficium-cli --help                   print this help
";

fn usage(entry: Entry) -> &'static str {
    match entry {
        Entry::App => APP_USAGE,
        Entry::Cli => CLI_USAGE,
    }
}

/// Runs the mode `args` (argv without the program name) names. Exit codes:
/// 0 success, 1 failure, 2 usage error, 3 export warnings with
/// `--deny-warnings`.
pub fn run(args: Vec<OsString>, entry: Entry) -> ExitCode {
    match dispatch(&args, entry) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Error: {e:?}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(args: &[OsString], entry: Entry) -> anyhow::Result<ExitCode> {
    let mut args = args.iter().peekable();
    let Some(first) = args.next() else {
        eprint!("{}", usage(entry));
        return Ok(ExitCode::from(2));
    };
    match first.to_string_lossy().as_ref() {
        "--mcp" => maleficium_mcp::serve_stdio()?,
        "export" => export::export_cli(args)?,
        "--version" => println!("maleficium {}", env!("CARGO_PKG_VERSION")),
        "--help" => print!("{}", usage(entry)),
        other => {
            eprintln!("error: unknown argument: {other}");
            eprint!("{}", usage(entry));
            return Ok(ExitCode::from(2));
        }
    }
    Ok(ExitCode::SUCCESS)
}
