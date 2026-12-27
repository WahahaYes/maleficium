//! The command-line modes of `maleficium` and `maleficium-cli`: argv in,
//! exit code out. The app hands over how it opens its window.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use mfw_project::Dirs;
use mfw_project::dirs::env_path;
use mfw_project::engine::EngineCfg;
use mfw_project::proc;
use mfw_service::log::{self, LogSink};
use mfw_service::{Service, ServiceConfig};

mod dirs;
mod export;
pub mod host;
pub mod launch;
pub mod life;
mod mcp;
mod pipe;

use host::Host;

/// Which binary called [`run`].
#[derive(Debug, Clone, Copy)]
pub enum Entry {
    /// `maleficium`, the desktop app, with what runs it as the host, or says
    /// why this process cannot be it. The flag says whether it starts with a
    /// window, and the arguments start the app again on the same folders and
    /// engine.
    App(fn(ServiceConfig, io::Result<Host>, bool, Vec<OsString>) -> anyhow::Result<()>),
    /// `maleficium-cli`, the command-line binary with no Tauri.
    Cli,
}

/// One line per mode, then the options.
const APP_USAGE: &str = "\
usage: maleficium [options]                open the editor
       maleficium [options] --background   run without a window until no agent is connected
       maleficium [options] --mcp          serve MCP over stdio
       maleficium [options] export <project-dir> --main <rel-tex> --out <dest> [--single-file] [--overwrite] [--deny-warnings]
       maleficium --version                print the version
       maleficium --help                   print this help
options (before or after the mode):
       --data-dir <dir>   keep state in <dir> and the cache in <dir>/cache
       --cache-dir <dir>  keep the cache in <dir>
       --engine <path>    run this engine binary
       --dumps <dir>      hand the engine these format dumps
       --tex <dir>        read the TeX files in <dir>, installed there when it is missing
                          (a folder that is there needs its bundle's SHA256SUM file)
";

/// One line per mode, then the options.
const CLI_USAGE: &str = "\
usage: maleficium-cli [options] --mcp          serve MCP over stdio
       maleficium-cli [options] export <project-dir> --main <rel-tex> --out <dest> [--single-file] [--overwrite] [--deny-warnings]
       maleficium-cli --version                print the version
       maleficium-cli --help                   print this help
options (before or after the mode):
       --data-dir <dir>   keep state in <dir> and the cache in <dir>/cache
       --cache-dir <dir>  keep the cache in <dir>
       --engine <path>    run this engine binary
       --dumps <dir>      hand the engine these format dumps
       --tex <dir>        read the TeX files in <dir>, installed there when it is missing
                          (a folder that is there needs its bundle's SHA256SUM file)
";

/// What a command line asks for.
#[derive(Debug, PartialEq)]
enum Mode {
    /// No mode named.
    Window,
    Background,
    Mcp,
    /// With its own arguments.
    Export(Vec<OsString>),
    Version,
    Help,
}

/// `--data-dir`, `--cache-dir`, `--engine`, `--dumps` and `--tex`, as absolute
/// paths.
#[derive(Debug, Default, PartialEq)]
struct Options {
    data_dir: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    engine: Option<PathBuf>,
    dumps: Option<PathBuf>,
    tex: Option<PathBuf>,
}

impl Options {
    fn dirs(&self) -> Dirs {
        dirs::resolve(self.data_dir.as_deref(), self.cache_dir.as_deref())
    }

    /// The arguments of an app on the same folders and engine, whatever its
    /// environment. An engine found beside this executable is not among them:
    /// in an AppImage it is gone once this process ends, and the app finds its
    /// own. Nor is the pinned TeX folder: a newer app may pin another.
    fn args(&self) -> Vec<OsString> {
        let dirs = self.dirs();
        let or_env = |option: &Option<PathBuf>, key| option.clone().or_else(|| env_path(key));
        let named = [
            ("--data-dir", Some(dirs.data().into())),
            ("--cache-dir", Some(dirs.cache().into())),
            ("--engine", or_env(&self.engine, "MFW_ENGINE")),
            ("--dumps", or_env(&self.dumps, "MFW_DUMPS")),
            ("--tex", or_env(&self.tex, "MFW_TEX")),
        ];
        let named = named
            .into_iter()
            .filter_map(|(option, path)| Some([option.into(), path?.into_os_string()]));
        named.flatten().collect()
    }

    /// The environment's config with these options over it, its panics logged.
    /// `private` says why the session is not the app's. A launch that shows the
    /// open window never calls it, and leaves the log alone.
    fn session(&self, private: Option<String>) -> ServiceConfig {
        let dirs = self.dirs();
        let env = EngineCfg::from_env(::dirs::data_local_dir());
        let engine = EngineCfg {
            exe: self.engine.clone().or(env.exe),
            dumps: self.dumps.clone().or(env.dumps),
            tex_pinned: self.tex.is_none() && env.tex_pinned,
            tex: self.tex.clone().unwrap_or(env.tex),
            precheck: None,
        };
        let path = log::file(&dirs);
        log::install_panic_hook(path.clone());
        ServiceConfig {
            dirs,
            engine,
            private,
            log: LogSink::File { path },
        }
    }
}

/// Reads `args` (argv without the program name): the options from any place,
/// then the mode and what follows it. An error is a usage error.
fn parse(args: Vec<OsString>) -> Result<(Mode, Options), String> {
    let mut options = Options::default();
    let mut rest = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let slot = match arg.to_str() {
            Some("--data-dir") => &mut options.data_dir,
            Some("--cache-dir") => &mut options.cache_dir,
            Some("--engine") => &mut options.engine,
            Some("--dumps") => &mut options.dumps,
            Some("--tex") => &mut options.tex,
            _ => {
                rest.push(arg);
                continue;
            }
        };
        let value = args
            .next()
            .filter(|value| !value.is_empty() && !value.as_encoded_bytes().starts_with(b"--"));
        let Some(value) = value else {
            return Err(format!("{} requires a value", arg.display()));
        };
        *slot = Some(mfw_project::dirs::absolute_path(value));
    }
    let mut rest = rest.into_iter();
    let Some(name) = rest.next() else {
        return Ok((Mode::Window, options));
    };
    let mode = match name.to_str() {
        Some("--background") => Mode::Background,
        Some("--mcp") => Mode::Mcp,
        Some("export") => return Ok((Mode::Export(rest.collect()), options)),
        Some("--version") => Mode::Version,
        Some("--help") => Mode::Help,
        _ => return Err(format!("unknown argument: {}", name.display())),
    };
    match rest.next() {
        Some(extra) => Err(format!(
            "unexpected argument after {}: {}",
            name.display(),
            extra.display()
        )),
        None => Ok((mode, options)),
    }
}

/// What the endpoint and MCP run in.
fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
}

/// Runs the mode `args` (argv without the program name) names. Exit codes:
/// 0 success, 1 failure, 2 usage error, 3 export warnings with
/// `--deny-warnings`.
pub fn run(args: Vec<OsString>, entry: Entry) -> ExitCode {
    match dispatch(args, entry, &mut io::stdout(), &mut io::stderr()) {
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
    args: Vec<OsString>,
    entry: Entry,
    out: &mut impl Write,
    err: &mut impl Write,
) -> anyhow::Result<ExitCode> {
    let usage = match entry {
        Entry::App(_) => APP_USAGE,
        Entry::Cli => CLI_USAGE,
    };
    let refused = match (parse(args), entry) {
        (Ok((mode @ (Mode::Window | Mode::Background), options)), Entry::App(app)) => {
            let window = mode == Mode::Window;
            let host = launch::hand_off(&options.dirs(), window, launch::PATIENCE);
            let Some(host) = host.transpose() else {
                return Ok(ExitCode::SUCCESS);
            };
            let config = options.session(None);
            let log = log::file(&config.dirs);
            let ran = app(config, host, window, options.args());
            // Nobody may see the stderr of an app without a window.
            if let Err(why) = &ran
                && !window
            {
                log::cannot_start(&log, &format!("{why:#}"));
            }
            ran?;
            return Ok(ExitCode::SUCCESS);
        }
        (Ok((Mode::Background, _)), Entry::Cli) => "unknown argument: --background".to_owned(),
        (Ok((Mode::Window, _)), Entry::Cli) => "no mode given".to_owned(),
        (Ok((Mode::Mcp, options)), entry) => {
            let exe = match entry {
                Entry::App(_) => {
                    proc::own_program().map_err(|e| format!("cannot find the app: {e}"))
                }
                Entry::Cli => Err("maleficium-cli has no app to start".to_owned()),
            };
            let args = options.args();
            let start = move || launch::background(exe.as_ref()?, &args);
            let private = |why| Service::new(options.session(Some(why)));
            pipe::serve_stdio(&options.dirs(), start, private)?;
            return Ok(ExitCode::SUCCESS);
        }
        (Ok((Mode::Export(args), options)), _) => {
            let private = "it is one export's".to_owned();
            return export::export_cli(args.iter(), options.session(Some(private)));
        }
        (Ok((Mode::Version, _)), _) => {
            writeln!(out, "maleficium {}", env!("CARGO_PKG_VERSION"))?;
            return Ok(ExitCode::SUCCESS);
        }
        (Ok((Mode::Help, _)), _) => {
            write!(out, "{usage}")?;
            return Ok(ExitCode::SUCCESS);
        }
        (Err(refused), _) => refused,
    };
    write!(err, "error: {refused}\n{usage}")?;
    Ok(ExitCode::from(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How the app answers `line`: exit code, stdout, stderr.
    fn app(line: &str) -> (ExitCode, String, String) {
        let args = line.split_whitespace().map(OsString::from).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let window = Entry::App(|_, _, _, _| anyhow::bail!("the window opened"));
        let code = dispatch(args, window, &mut out, &mut err).expect("no window");
        (
            code,
            String::from_utf8(out).expect("utf-8 stdout"),
            String::from_utf8(err).expect("utf-8 stderr"),
        )
    }

    #[test]
    fn the_app_prints_its_usage_its_version_and_what_it_refuses() {
        let version = format!("maleficium {}\n", env!("CARGO_PKG_VERSION"));
        for (line, stdout) in [("--help", APP_USAGE), ("--version", &version)] {
            let expected = (ExitCode::SUCCESS, stdout.to_owned(), String::new());
            assert_eq!(app(line), expected, "{line}");
        }
        for (line, refused) in [
            ("--bogus", "unknown argument: --bogus"),
            ("x --mcp", "unknown argument: x"),
            ("--engine", "--engine requires a value"),
            ("--mcp --data-dir", "--data-dir requires a value"),
            ("--data-dir --mcp", "--data-dir requires a value"),
            ("--version x", "unexpected argument after --version: x"),
        ] {
            let stderr = format!("error: {refused}\n{APP_USAGE}");
            let expected = (ExitCode::from(2), String::new(), stderr);
            assert_eq!(app(line), expected, "{line}");
        }
    }

    #[test]
    fn the_window_opens_on_the_options() {
        let window = Entry::App(|config, host, window, args| {
            assert!(host.is_ok() && window);
            assert_eq!(config.private, None);
            assert!(config.dirs.data().ends_with("window/D"));
            assert!(!config.engine.tex_pinned);
            // Its restart has a window too, and names every folder.
            let again = Options {
                data_dir: Some(config.dirs.data().into()),
                cache_dir: Some(config.dirs.cache().into()),
                engine: config.engine.exe.filter(|p| p.ends_with("E")),
                dumps: config.engine.dumps.filter(|p| p.ends_with("U")),
                tex: Some(config.engine.tex).filter(|p| p.ends_with("T")),
            };
            assert!(again.engine.is_some() && again.dumps.is_some() && again.tex.is_some());
            assert_eq!(parse(args), Ok((Mode::Window, again)));
            Ok(())
        });
        let data = mfw_project::test_scratch::dir("window").join("D");
        let mut args = ["--engine", "E", "--dumps", "U", "--tex", "T", "--data-dir"]
            .map(OsString::from)
            .to_vec();
        args.push(data.clone().into());
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = dispatch(args, window, &mut out, &mut err).expect("the window opens");
        assert_eq!((code, out, err), (ExitCode::SUCCESS, vec![], vec![]));
        #[cfg(unix)]
        {
            let endpoint = mfw_project::endpoint::path(&Dirs::under(&data)).expect("an endpoint");
            let lock = PathBuf::from(endpoint.to_string()).with_extension("lock");
            std::fs::remove_file(lock).expect("the endpoint's lock file");
        }
    }

    #[test]
    fn options_go_before_or_after_the_mode() {
        let parsed = |line: &str| parse(line.split_whitespace().map(OsString::from).collect());
        let path = |p: &str| Some(mfw_project::dirs::absolute_path(p));
        let on_d = || Options {
            data_dir: path("D"),
            ..Options::default()
        };
        let all = || Options {
            cache_dir: path("C"),
            engine: path("E"),
            dumps: path("U"),
            tex: path("T"),
            ..on_d()
        };
        let export = || Mode::Export(["p", "--out", "o"].map(OsString::from).into());
        for (line, mode, options) in [
            ("", Mode::Window, Options::default()),
            ("--data-dir D", Mode::Window, on_d()),
            ("--data-dir D --background", Mode::Background, on_d()),
            ("--data-dir D --mcp", Mode::Mcp, on_d()),
            ("--mcp --data-dir D", Mode::Mcp, on_d()),
            (
                "--dumps U --data-dir D --tex T --cache-dir C --engine E export p --out o",
                export(),
                all(),
            ),
            (
                "export p --engine E --cache-dir C --out o --data-dir D --dumps U --tex T",
                export(),
                all(),
            ),
        ] {
            assert_eq!(parsed(line), Ok((mode, options)), "{line}");
        }
    }
}
