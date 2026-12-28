//! A stand-in for `maleficium`, for tests: all its modes, and an app that opens
//! no window.
//!
//! An app that would have a window prints `open` once it lets agents in, and
//! runs until its stdin closes. One without ends soon after the last agent left.

use std::ffi::OsString;
use std::io::Read;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;

use mfw_cli::Entry;
use mfw_cli::host::Host;
use mfw_cli::life::Life;
use mfw_service::{Service, ServiceConfig};

fn main() -> ExitCode {
    mfw_cli::run(std::env::args_os().skip(1).collect(), Entry::App(app))
}

fn app(
    config: ServiceConfig,
    host: std::io::Result<Host>,
    window: bool,
    _: Vec<OsString>,
) -> anyhow::Result<()> {
    let life = Life::new(Duration::from_secs(3));
    let _window = window.then(|| life.stay());
    let (exit, unused) = mpsc::channel();
    let hosting = host?.serve(
        Service::new(config),
        life,
        |_| Err("it has no window".to_owned()),
        move || drop(exit),
    );
    if window {
        println!("open");
        std::io::stdin().read_to_end(&mut Vec::new())?;
    } else {
        // Ends once `exit` is dropped.
        for () in unused {}
    }
    hosting.quit();
    Ok(())
}
