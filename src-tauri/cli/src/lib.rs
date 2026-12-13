//! The command-line modes of `maleficium` and `maleficium-cli`: argv in,
//! exit code out. The app keeps its window and `--render-posters` and hands
//! every other argument list here.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

use maleficium_core::{Core, CoreConfig};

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
    match dispatch(&args, entry, &mut io::stdout(), &mut io::stderr()) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Error: {e:?}");
            ExitCode::FAILURE
        }
    }
}

/// [`run`] before its error report. `--version`, `--help` and usage errors
/// write to `out` and `err`; `--mcp` and `export` use the process's own
/// stdio.
fn dispatch(
    args: &[OsString],
    entry: Entry,
    out: &mut impl Write,
    err: &mut impl Write,
) -> anyhow::Result<ExitCode> {
    let mut args = args.iter().peekable();
    let Some(first) = args.next() else {
        write!(err, "{}", usage(entry))?;
        return Ok(ExitCode::from(2));
    };
    match first.to_string_lossy().as_ref() {
        "--mcp" => maleficium_mcp::serve_stdio(Core::new(CoreConfig::from_env()))?,
        "export" => export::export_cli(args, CoreConfig::from_env())?,
        "--version" => writeln!(out, "maleficium {}", env!("CARGO_PKG_VERSION"))?,
        "--help" => write!(out, "{}", usage(entry))?,
        other => {
            writeln!(err, "error: unknown argument: {other}")?;
            write!(err, "{}", usage(entry))?;
            return Ok(ExitCode::from(2));
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `args` as the app would hand them over: exit code, stdout, stderr.
    fn app(args: &[&str]) -> (ExitCode, String, String) {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = dispatch(&args, Entry::App, &mut out, &mut err).expect("no I/O error");
        (
            code,
            String::from_utf8(out).expect("utf-8 stdout"),
            String::from_utf8(err).expect("utf-8 stderr"),
        )
    }

    #[test]
    fn app_help_prints_the_app_usage() {
        assert_eq!(
            app(&["--help"]),
            (ExitCode::SUCCESS, APP_USAGE.to_owned(), String::new())
        );
    }

    #[test]
    fn app_version_prints_the_app_version() {
        let version = format!("maleficium {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(
            app(&["--version"]),
            (ExitCode::SUCCESS, version, String::new())
        );
    }

    #[test]
    fn app_unknown_argument_exits_2_with_the_app_usage() {
        let err = format!("error: unknown argument: --bogus\n{APP_USAGE}");
        assert_eq!(app(&["--bogus"]), (ExitCode::from(2), String::new(), err));
    }

    #[test]
    fn app_no_arguments_exit_2_with_the_app_usage() {
        assert_eq!(
            app(&[]),
            (ExitCode::from(2), String::new(), APP_USAGE.to_owned())
        );
    }
}
