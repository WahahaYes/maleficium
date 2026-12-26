//! `maleficium-engine <subcommand>`: the native engines the app and the MCP
//! server run as a killable child. `compile` is Tectonic's `-X compile` with
//! the arguments the app uses and the same plain status lines on stderr;
//! `convert` is latexml; `dump` generates latexml's format dumps;
//! `synctex` answers forward and inverse SyncTeX queries; `tex` installs the
//! folder of TeX files the others read; `kpsewhich` is the file finder latexml
//! runs (the engine also answers as it when started under that name, see
//! `session.rs`). With `MFW_ENDS_WITH_STDIN` set, it ends as soon as its stdin
//! closes.

mod compile;
mod convert;
mod dump;
mod graphics;
mod kpsewhich;
mod session;
mod synctex;
mod tex;
mod tex_files;

/// End this process and its children when stdin closes. The app sets
/// `MFW_ENDS_WITH_STDIN` and holds the other end, so an app that is killed leaves
/// no engine running. On Windows its job object does this. The thread that waits
/// never touches the environment, which is set after it starts.
#[cfg(unix)]
fn end_with_stdin() {
    if std::env::var_os("MFW_ENDS_WITH_STDIN").is_none() {
        return;
    }
    std::thread::spawn(|| {
        // necro-allow rust/swallowed-error: an stdin that cannot be read has no app behind it either
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        // SAFETY: plain syscalls. The app starts the engine as the leader of a
        // group, whose other processes are its children; 0 names that group.
        // Neither end runs exit handlers beside the engine's threads.
        unsafe {
            if libc::getpgrp() == libc::getpid() {
                libc::kill(0, libc::SIGKILL);
            }
            libc::_exit(1)
        }
    });
}

fn main() {
    let mut args = std::env::args_os();
    // Checked first and kept trivial: latexml spawns this once per file lookup.
    let argv0 = args.next();
    if kpsewhich::invoked_as_kpsewhich(argv0.as_ref()) {
        std::process::exit(kpsewhich::run(args.collect()));
    }
    #[cfg(unix)]
    end_with_stdin();
    let code = match args.next().and_then(|a| a.into_string().ok()).as_deref() {
        Some("compile") => compile::run(args.collect()),
        Some("convert") => convert::run(args.collect()),
        Some("dump") => dump::run(args.collect()),
        Some("synctex") => synctex::run(args.collect()),
        Some("tex") => tex::run(args.collect()),
        Some("kpsewhich") => kpsewhich::run(args.collect()),
        _ => {
            eprintln!("usage: maleficium-engine compile|convert|dump|synctex|tex|kpsewhich ...");
            2
        }
    };
    std::process::exit(code);
}
