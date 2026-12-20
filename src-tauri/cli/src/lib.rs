//! The command-line modes of `maleficium` and `maleficium-cli`: argv in,
//! exit code out. The app keeps its window and `--render-posters` and hands
//! every other argument list here.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use maleficium_core::{Core, CoreConfig, EngineCfg};

mod export;

/// Which binary called [`run`]: it picks the usage text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Entry {
    /// `maleficium`, the desktop app.
    App,
    /// `maleficium-cli`, the command-line binary with no Tauri.
    Cli,
}

/// One line per mode, then the options; with no arguments the app opens
/// its window.
const APP_USAGE: &str = "\
usage: maleficium                          open the editor
       maleficium [options] --mcp          serve MCP over stdio
       maleficium --render-posters --webview-dir <dir>  the poster child: jobs over stdin/stdout
       maleficium [options] export <project-dir> --main <rel-tex> --out <dest> [--single-file] [--deny-warnings]
       maleficium --version                print the version
       maleficium --help                   print this help
options (for --mcp and export; the editor window takes none):
       --data-dir <dir>  keep state in <dir> and the cache in <dir>/cache
       --engine <path>   run this engine binary
       --dumps <dir>     hand the engine these format dumps
";

/// One line per mode, then the options.
const CLI_USAGE: &str = "\
usage: maleficium-cli [options] --mcp          serve MCP over stdio
       maleficium-cli [options] export <project-dir> --main <rel-tex> --out <dest> [--single-file] [--deny-warnings]
       maleficium-cli --version                print the version
       maleficium-cli --help                   print this help
options (for --mcp and export):
       --data-dir <dir>  keep state in <dir> and the cache in <dir>/cache
       --engine <path>   run this engine binary
       --dumps <dir>     hand the engine these format dumps
";

/// `--data-dir`, `--engine` and `--dumps`, given ahead of the mode.
#[derive(Debug, Default)]
struct Options {
    data_dir: Option<PathBuf>,
    engine: Option<PathBuf>,
    dumps: Option<PathBuf>,
}

impl Options {
    fn is_empty(&self) -> bool {
        self.data_dir.is_none() && self.engine.is_none() && self.dumps.is_none()
    }

    /// The environment's config with these options over it, the poster
    /// child being `entry`'s app binary.
    fn config(self, entry: Entry) -> CoreConfig {
        let env = EngineCfg::from_env();
        CoreConfig {
            dirs: maleficium_core::os_dirs(self.data_dir.as_deref()),
            engine: EngineCfg {
                exe: self.engine.or(env.exe),
                dumps: self.dumps.or(env.dumps),
                precheck: None,
            },
            poster_exe: poster_exe(entry),
        }
    }
}

/// The app binary that renders posters: `maleficium` itself, or the one
/// beside `maleficium-cli`; none when `maleficium-cli` stands alone.
fn poster_exe(entry: Entry) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    match entry {
        Entry::App => Some(exe),
        Entry::Cli => Some(
            exe.parent()?
                .join(format!("maleficium{}", std::env::consts::EXE_SUFFIX)),
        )
        .filter(|p| p.is_file()),
    }
}

/// The error for options given without `--mcp` or `export`.
fn no_mode(entry: Entry) -> &'static str {
    match entry {
        Entry::App => {
            "--data-dir, --engine and --dumps go with --mcp or export; the editor window takes none"
        }
        Entry::Cli => "--data-dir, --engine and --dumps go with --mcp or export",
    }
}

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
    let mut options = Options::default();
    let first = loop {
        let Some(arg) = args.next() else {
            if !options.is_empty() {
                writeln!(err, "error: {}", no_mode(entry))?;
            }
            write!(err, "{}", usage(entry))?;
            return Ok(ExitCode::from(2));
        };
        let slot = match arg.to_string_lossy().as_ref() {
            "--data-dir" => &mut options.data_dir,
            "--engine" => &mut options.engine,
            "--dumps" => &mut options.dumps,
            _ => break arg,
        };
        let Some(value) = args.next() else {
            writeln!(err, "error: {} requires a value", arg.to_string_lossy())?;
            write!(err, "{}", usage(entry))?;
            return Ok(ExitCode::from(2));
        };
        *slot = Some(maleficium_core::absolute_path(value));
    };
    let mode = first.to_string_lossy();
    if matches!(mode.as_ref(), "--mcp" | "--version" | "--help")
        && let Some(extra) = args.peek()
    {
        writeln!(
            err,
            "error: unexpected argument after {mode}: {}; options go before the mode",
            extra.to_string_lossy()
        )?;
        write!(err, "{}", usage(entry))?;
        return Ok(ExitCode::from(2));
    }
    match mode.as_ref() {
        "--mcp" => maleficium_mcp::serve_stdio(Core::new(options.config(entry)))?,
        "export" => export::export_cli(args, options.config(entry))?,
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
    fn app_data_dir_without_a_mode_exits_2_saying_the_window_takes_none() {
        let err = format!("error: {}\n{APP_USAGE}", no_mode(Entry::App));
        assert_eq!(
            app(&["--data-dir", "/d"]),
            (ExitCode::from(2), String::new(), err)
        );
    }

    #[test]
    fn app_option_without_a_value_exits_2() {
        let err = format!("error: --engine requires a value\n{APP_USAGE}");
        assert_eq!(app(&["--engine"]), (ExitCode::from(2), String::new(), err));
    }

    #[test]
    fn an_option_after_mcp_exits_2_saying_options_go_first() {
        let err = format!(
            "error: unexpected argument after --mcp: --data-dir; options go before the mode\n{APP_USAGE}"
        );
        assert_eq!(
            app(&["--mcp", "--data-dir", "/d"]),
            (ExitCode::from(2), String::new(), err)
        );
    }

    #[test]
    fn an_argument_after_version_exits_2() {
        let err = format!(
            "error: unexpected argument after --version: x; options go before the mode\n{APP_USAGE}"
        );
        assert_eq!(
            app(&["--version", "x"]),
            (ExitCode::from(2), String::new(), err)
        );
    }

    #[test]
    fn options_name_the_dirs_and_the_engine() {
        let cfg = Options {
            data_dir: Some(PathBuf::from("/d")),
            engine: Some(PathBuf::from("/e")),
            dumps: Some(PathBuf::from("/u")),
        }
        .config(Entry::App);
        assert_eq!(
            cfg.poster_exe,
            std::env::current_exe().ok(),
            "the app renders its own posters"
        );
        assert_eq!(
            cfg.dirs,
            maleficium_core::Dirs::under(std::path::Path::new("/d"))
        );
        assert_eq!(cfg.engine.exe, Some(PathBuf::from("/e")));
        assert_eq!(cfg.engine.dumps, Some(PathBuf::from("/u")));
    }

    #[test]
    fn app_no_arguments_exit_2_with_the_app_usage() {
        assert_eq!(
            app(&[]),
            (ExitCode::from(2), String::new(), APP_USAGE.to_owned())
        );
    }
}
