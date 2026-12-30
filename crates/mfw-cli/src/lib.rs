//! The command-line modes of `maleficium`: argv in, exit code out. The app
//! hands over how it opens its window.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use mfw_project::Dirs;
use mfw_project::dirs::env_path;
use mfw_project::engine::EngineCfg;
use mfw_project::proc;
use mfw_service::log;
use mfw_service::{Service, ServiceConfig};

mod dirs;
mod export;
pub mod host;
pub mod launch;
pub mod life;
mod mcp;
mod relay;

use host::Host;

/// Runs the desktop app, with what makes it the host, or says why this process
/// cannot be it. The flag says whether it starts with a window, and the
/// arguments start the app again on the same folders and engine.
type App = fn(ServiceConfig, io::Result<Host>, bool, Vec<OsString>) -> anyhow::Result<()>;

/// One line per mode, then the options.
const USAGE: &str = "\
usage: maleficium [options]                open the editor
       maleficium [options] --background   run without a window until no agent is connected
       maleficium [options] --mcp          serve MCP over stdio
       maleficium [options] export <project-dir> --main <rel-tex> --out <dest> [--overwrite] [--deny-warnings]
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

/// What a command line asks for.
#[derive(PartialEq)]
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
#[derive(Default)]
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
        log::install_panic_hook(log::file(&dirs));
        ServiceConfig {
            dirs,
            engine,
            private,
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
pub fn run(args: Vec<OsString>, app: App) -> ExitCode {
    let (mode, options) = match parse(args) {
        Ok(parsed) => parsed,
        Err(refused) => {
            eprint!("error: {refused}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    dispatch(mode, options, app).unwrap_or_else(|e| {
        // A closed stderr is no reason to panic.
        let _ = writeln!(io::stderr(), "Error: {e:?}");
        ExitCode::FAILURE
    })
}

/// [`run`] once the arguments are read, before its error report.
fn dispatch(mode: Mode, options: Options, app: App) -> anyhow::Result<ExitCode> {
    match mode {
        Mode::Window | Mode::Background => {
            let window = mode == Mode::Window;
            let host = launch::hand_off(&options.dirs(), window);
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
        }
        Mode::Mcp => {
            let exe = proc::own_program().map_err(|e| format!("cannot find the app: {e}"));
            let args = options.args();
            let start = move || launch::background(exe.as_ref()?, &args);
            let dirs = options.dirs();
            let private = move |why| Service::new(options.session(Some(why)));
            relay::serve_stdio(dirs, start, private)?;
        }
        Mode::Export(args) => {
            let private = "it is one export's".to_owned();
            return export::export_cli(args.iter(), options.session(Some(private)));
        }
        Mode::Version => writeln!(io::stdout(), "maleficium {}", env!("CARGO_PKG_VERSION"))?,
        Mode::Help => write!(io::stdout(), "{USAGE}")?,
    }
    Ok(ExitCode::SUCCESS)
}
