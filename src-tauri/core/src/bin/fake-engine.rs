//! A scripted stand-in for the engine and the poster child, for tests.
//!
//! `FAKE_ENGINE_SCRIPT` names a file of JSON lines, each one entry
//! `{"<subcommand>": [step, …]}`; unset, it is `fake-engine.jsonl` in the
//! working directory if present, for runs the core spawns in a project.
//! The n-th run of a subcommand plays its n-th entry (the last one
//! repeats); a count per subcommand is kept beside the script. `--render-posters <root>` is the subcommand `render-posters`.
//! Each run first appends `{argv, cwd, env}` (the `MALEFICIUM_*` and
//! `TECTONIC_*` variables) to `FAKE_ENGINE_LOG`. With no script it exits 0.
//!
//! Steps: `{"out": s}`, `{"err": s}` (a line on stdout or stderr);
//! `{"write": {"path": p, "copy": f}}` or `{"write": {"path": p, "text": s}}`;
//! `{"write_partial": …}` (the first half of the same bytes); `{"exit": n}`;
//! `{"sleep_ms": n}`; `{"hang": "pipes-open"}` or `{"hang": "pipes-closed"}`;
//! `{"spawn_holder": true}` (a grandchild holding stdout and stderr, whose
//! pid is printed as `holder <pid>`); `{"spam": s}` (`s` on stdout
//! nonstop until killed); `{"abort": true}`. For the poster
//! child, `{"png": f}` and `{"error": s}` answer the next request line on
//! stdin. In `path`, `{outdir}`, `{out}`, `{log}` and `{cwd}` stand for the
//! `--outdir`, `--out` and `--log` arguments and the working directory; relative
//! `copy` files resolve against the script's folder. A run with no `exit`
//! step exits 0.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use maleficium_core::widgets::poster::{PosterOutcome, PosterRendered};
use serde_json::{Value, json};

/// How long a hang lasts: long past any test deadline, short enough that a
/// process a failed test leaves behind still goes away.
const HANG: Duration = Duration::from_secs(600);

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    if argv.get(1).is_some_and(|a| a == "__hold") {
        std::thread::sleep(HANG);
        return;
    }
    let sub = match argv.get(1).map(String::as_str) {
        Some("--render-posters") => "render-posters".to_string(),
        Some(s) => s.to_string(),
        None => String::new(),
    };
    if let Err(e) = log(&argv) {
        fail(&format!("cannot write FAKE_ENGINE_LOG: {e}"));
    }
    let Some(script) = std::env::var_os("FAKE_ENGINE_SCRIPT")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from("fake-engine.jsonl")).filter(|p| p.is_file()))
    else {
        return;
    };
    let steps = match entry(&script, &sub) {
        Ok(s) => s,
        Err(e) => fail(&e),
    };
    let base = script.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut requests = std::io::stdin().lock().lines();
    for step in steps {
        if let Err(e) = play(&step, &argv, &base, &mut requests) {
            fail(&format!("step {step}: {e}"));
        }
    }
}

fn fail(msg: &str) -> ! {
    eprintln!("fake-engine: {msg}");
    std::process::exit(101);
}

fn log(argv: &[String]) -> std::io::Result<()> {
    let Some(path) = std::env::var_os("FAKE_ENGINE_LOG") else {
        return Ok(());
    };
    let env: serde_json::Map<String, Value> = std::env::vars()
        .filter(|(k, _)| k.starts_with("MALEFICIUM_") || k.starts_with("TECTONIC_"))
        .map(|(k, v)| (k, Value::String(v)))
        .collect();
    let cwd = std::env::current_dir()?;
    let line = json!({"argv": argv, "cwd": cwd, "env": env});
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(f, "{line}")
}

/// This run's entry for `sub`, counting the run.
fn entry(script: &Path, sub: &str) -> Result<Vec<Value>, String> {
    let text = std::fs::read_to_string(script)
        .map_err(|e| format!("cannot read {}: {e}", script.display()))?;
    let mut entries = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let v: Value = serde_json::from_str(line).map_err(|e| format!("bad line {line}: {e}"))?;
        if let Some(steps) = v.get(sub) {
            let steps = steps
                .as_array()
                .ok_or_else(|| format!("{sub}: steps must be a list"))?;
            entries.push(steps.clone());
        }
    }
    let counter = script.with_extension(format!("count-{sub}"));
    let n: usize = std::fs::read_to_string(&counter)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    std::fs::write(&counter, (n + 1).to_string())
        .map_err(|e| format!("cannot write {}: {e}", counter.display()))?;
    Ok(entries
        .get(n)
        .or(entries.last())
        .cloned()
        .unwrap_or_default())
}

fn play(
    step: &Value,
    argv: &[String],
    base: &Path,
    requests: &mut impl Iterator<Item = std::io::Result<String>>,
) -> Result<(), String> {
    let obj = step.as_object().ok_or("a step is an object")?;
    let (kind, arg) = obj.iter().next().ok_or("an empty step")?;
    match kind.as_str() {
        "out" => {
            let mut o = std::io::stdout().lock();
            writeln!(o, "{}", text(arg)?).map_err(|e| e.to_string())?;
            o.flush().map_err(|e| e.to_string())
        }
        "err" => writeln!(std::io::stderr(), "{}", text(arg)?).map_err(|e| e.to_string()),
        "write" => write(arg, argv, base, false),
        "write_partial" => write(arg, argv, base, true),
        "exit" => {
            let code = arg.as_i64().ok_or("exit takes a number")?;
            std::process::exit(i32::try_from(code).map_err(|e| e.to_string())?)
        }
        "sleep_ms" => {
            std::thread::sleep(Duration::from_millis(
                arg.as_u64().ok_or("sleep_ms takes a number")?,
            ));
            Ok(())
        }
        "hang" => {
            match text(arg)? {
                "pipes-open" => {}
                "pipes-closed" => close_pipes(),
                other => return Err(format!("unknown hang {other}")),
            }
            std::thread::sleep(HANG);
            Ok(())
        }
        "spawn_holder" => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let holder = std::process::Command::new(exe)
                .arg("__hold")
                .stdin(std::process::Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?;
            let mut o = std::io::stdout().lock();
            writeln!(o, "holder {}", holder.id()).map_err(|e| e.to_string())?;
            o.flush().map_err(|e| e.to_string())
        }
        "spam" => {
            let line = text(arg)?;
            let end = std::time::Instant::now() + HANG;
            let mut o = std::io::stdout().lock();
            while std::time::Instant::now() < end {
                writeln!(o, "{line}").map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        "abort" => std::process::abort(),
        "png" => answer(requests, |req| poster(req, &base.join(text(arg)?))),
        "error" => answer(requests, |_| Err(text(arg)?.to_string())),
        other => Err(format!("unknown step {other}")),
    }
}

fn text(v: &Value) -> Result<&str, String> {
    v.as_str().ok_or_else(|| format!("{v} is not a string"))
}

/// The value after `flag` in `argv`.
fn flag<'a>(argv: &'a [String], flag: &str) -> Option<&'a str> {
    let i = argv.iter().position(|a| a == flag)?;
    argv.get(i + 1).map(String::as_str)
}

fn write(arg: &Value, argv: &[String], base: &Path, partial: bool) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut path = text(&arg["path"])?.replace("{cwd}", &cwd.to_string_lossy());
    for (name, f) in [
        ("{outdir}", "--outdir"),
        ("{out}", "--out"),
        ("{log}", "--log"),
    ] {
        if path.contains(name) {
            let v = flag(argv, f).ok_or_else(|| format!("{name} without {f}"))?;
            path = path.replace(name, v);
        }
    }
    let mut bytes = match (arg.get("copy"), arg.get("text")) {
        (Some(c), _) => {
            let src = base.join(text(c)?);
            std::fs::read(&src).map_err(|e| format!("cannot read {}: {e}", src.display()))?
        }
        (None, Some(t)) => text(t)?.as_bytes().to_vec(),
        (None, None) => return Err("write needs copy or text".into()),
    };
    if partial {
        bytes.truncate(bytes.len() / 2);
    }
    let path = cwd.join(path);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Close this process's stdout and stderr, so the parent's readers see EOF.
fn close_pipes() {
    #[cfg(unix)]
    {
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
        for fd in [std::io::stdout().as_raw_fd(), std::io::stderr().as_raw_fd()] {
            // SAFETY: nothing writes to stdout or stderr after this; the
            // process only sleeps until it is killed.
            drop(unsafe { OwnedFd::from_raw_fd(fd) });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        for h in [
            std::io::stdout().as_raw_handle(),
            std::io::stderr().as_raw_handle(),
        ] {
            // SAFETY: as above.
            drop(unsafe { OwnedHandle::from_raw_handle(h) });
        }
    }
}

/// Read the next request line and print the answer the poster child gives.
fn answer(
    requests: &mut impl Iterator<Item = std::io::Result<String>>,
    f: impl FnOnce(&Value) -> Result<PosterOutcome, String>,
) -> Result<(), String> {
    let line = loop {
        match requests.next() {
            Some(Ok(l)) if l.trim().is_empty() => continue,
            Some(Ok(l)) => break l,
            Some(Err(e)) => return Err(e.to_string()),
            None => return Err("no request left on stdin".into()),
        }
    };
    let req: Value = serde_json::from_str(&line).map_err(|e| format!("bad request: {e}"))?;
    let out = match f(&req) {
        Ok(r) => json!({"ok": true, "result": r}),
        Err(e) => json!({"ok": false, "error": e}),
    };
    let mut o = std::io::stdout().lock();
    writeln!(o, "{out}").map_err(|e| e.to_string())?;
    o.flush().map_err(|e| e.to_string())
}

/// Copy `png` to the request's `outPath` and describe it as rendered.
fn poster(req: &Value, png: &Path) -> Result<PosterOutcome, String> {
    use sha2::{Digest, Sha256};
    let out = text(&req["outPath"])?;
    let bytes = std::fs::read(png).map_err(|e| format!("cannot read {}: {e}", png.display()))?;
    let dim = |at: usize| -> Result<u32, String> {
        let b: [u8; 4] = bytes
            .get(at..at + 4)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| format!("{} is not a png", png.display()))?;
        Ok(u32::from_be_bytes(b))
    };
    let (width, height) = (dim(16)?, dim(20)?);
    std::fs::write(out, &bytes).map_err(|e| format!("cannot write {out}: {e}"))?;
    let sha256 = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(PosterOutcome::Rendered(PosterRendered {
        widget_id: text(&req["widgetId"])?.to_string(),
        path: out.to_string(),
        width,
        height,
        sha256,
    }))
}
