//! Each mode of `maleficium-cli`, run as the built binary: what it prints
//! and the exit code it ends with.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use mfw_project::test_scratch::dir as scratch;
use mfw_project::testing::{fake_engine, tex_files};
use serde_json::json;

/// How long the MCP test waits on the server before it fails.
const DEADLINE: Duration = Duration::from_secs(30);

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_maleficium-cli"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("maleficium-cli runs")
}

/// The entries of the log in the data folder `data`.
fn logged(data: &Path) -> Vec<serde_json::Value> {
    let log = std::fs::read_to_string(data.join("maleficium-log/log.jsonl")).expect("a log");
    let entries = log.lines().map(serde_json::from_str);
    entries.collect::<Result<_, _>>().expect("JSON lines")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn version_prints_the_app_version() {
    let out = cli(&["--version"]);
    assert_eq!(
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned()
        ),
        (
            Some(0),
            format!("maleficium {}\n", env!("CARGO_PKG_VERSION"))
        )
    );
}

#[test]
fn help_prints_every_mode_to_stdout() {
    let out = cli(&["--help"]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0));
    for mode in [
        "[options] --mcp",
        "[options] export <project-dir>",
        "--version",
        "--help",
    ] {
        assert!(
            text.contains(&format!("maleficium-cli {mode}")),
            "{mode} missing from:\n{text}"
        );
    }
}

#[test]
fn an_unknown_argument_exits_2_with_the_usage() {
    let out = cli(&["--bogus"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).starts_with("error: unknown argument: --bogus\nusage: maleficium-cli"));
}

#[test]
fn no_arguments_exit_2_with_the_usage() {
    let out = cli(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).starts_with("error: no mode given\nusage: maleficium-cli"));
}

/// Each way an export ends, on the fake engine: the arguments after
/// `export`, the exit code, and what stderr says.
#[test]
fn export_ends_with_the_code_of_its_outcome() {
    let compile = |sidecar: &str| {
        json!({"compile": [
            {"write": {"path": "{outdir}/main.pdf", "text": "%PDF%%EOF"}},
            {"write": {"path": "{outdir}/main.mfw", "text": sidecar}},
        ]})
    };
    let convert = |body: &str| {
        let page = format!(
            r#"<article class="ltx_document"><h1 class="ltx_title ltx_title_document">Hi</h1>{body}</article>"#
        );
        json!({"convert": [{"write": {"path": "{out}", "text": page}}]})
    };
    let widget =
        "mfw 2\nwidget|demo|widgets/demo||||height=60pt|A demo\nsize|demo|80pt|60pt|345pt\n";
    let placed = r#"<p class="ltx_p"><span class="ltx_text m-widget"></span></p>"#;
    let dir = scratch("modes-export");
    for (project, script) in [
        ("plain", [compile("mfw 2\n"), convert("")]),
        ("widget", [compile(widget), convert(placed)]),
        (
            "broken",
            [
                json!({"compile": [{"err": "note: hidden"}, {"err": "! no such macro"}, {"exit": 1}]}),
                json!({}),
            ],
        ),
        (
            "biber",
            [
                json!({"compile": [{"err": "note: Running external tool biber ..."}, {"err": "error: No such file or directory (os error 2)"}, {"exit": 1}]}),
                json!({}),
            ],
        ),
        ("stuck", [json!({}), json!({})]),
    ] {
        let page = dir.join(project).join("widgets/demo");
        std::fs::create_dir_all(&page).expect("a project");
        std::fs::write(page.join("index.html"), "<p>demo</p>").expect("a widget's page");
        std::fs::write(dir.join(project).join("main.tex"), "Hi\n").expect("a main file");
        let script = script.map(|line| line.to_string()).join("\n");
        std::fs::write(dir.join(project).join("fake-engine.jsonl"), script).expect("a script");
    }
    // Each project has its own data folder. A file stands where stuck's
    // engine cache goes, so its compile fails before it logs a line.
    let data = |project: &str| dir.join("data").join(project);
    std::fs::create_dir_all(data("stuck/cache")).expect("a cache folder");
    std::fs::write(data("stuck/cache/maleficium-tectonic"), "").expect("a file");
    let engine = fake_engine();

    for (args, code, says) in [
        (
            "plain --main main.tex --out out --deny-warnings",
            0,
            "export succeeded: ",
        ),
        // The folder the row above wrote is replaced only when told to, and
        // nothing compiles before the refusal.
        (
            "broken --main main.tex --out out",
            1,
            "already exists: pass --overwrite to replace it",
        ),
        (
            "plain --main main.tex --out out --overwrite",
            0,
            "export succeeded: ",
        ),
        (
            "plain --main main.tex --out out.html --single-file",
            0,
            "export succeeded: ",
        ),
        (
            "widget --main main.tex --out out --overwrite",
            0,
            "placeholder-poster: widget demo",
        ),
        (
            "widget --main main.tex --out out --overwrite --deny-warnings",
            3,
            "placeholder-poster: widget demo",
        ),
        ("broken --main main.tex --out new", 1, "! no such macro\n"),
        (
            "biber --main main.tex --out new",
            1,
            "error: No such file or directory (os error 2)\nbiber is not installed: ",
        ),
        (
            "stuck --main main.tex --out new",
            1,
            "engine cache unreachable",
        ),
        (
            "plain --main gone.tex --out new",
            1,
            "Error: compile start failed: ",
        ),
        (
            "plain --main main.tex --out plain/in",
            1,
            "Error: export failed: ",
        ),
        (
            "absent --main main.tex --out out",
            1,
            "Error: project directory does not exist: absent",
        ),
        ("plain --out out", 2, "error: --main is required"),
        ("plain --main main.tex", 2, "error: --out is required"),
        ("plain --main", 2, "error: --main requires a value"),
        (
            "plain --main ../main.tex --out out",
            2,
            "error: forbidden path",
        ),
        (
            "plain --main main.tex --out out --zip",
            2,
            "error: unknown argument: --zip",
        ),
        ("", 2, "error: missing <project-dir>"),
    ] {
        let data = data(args.split(' ').next().unwrap_or_default());
        let out = Command::new(env!("CARGO_BIN_EXE_maleficium-cli"))
            .current_dir(&dir)
            .env_remove("MFW_CACHE_DIR")
            .arg("--data-dir")
            .arg(&data)
            .arg("--engine")
            .arg(&engine)
            .arg("--tex")
            .arg(tex_files())
            .arg("export")
            .args(args.split_whitespace())
            .stdin(Stdio::null())
            .output()
            .expect("maleficium-cli runs");
        let err = stderr(&out);
        assert_eq!(out.status.code(), Some(code), "{args}: {err}");
        assert!(err.contains(says), "{args}: {err}");
        assert_eq!(err.starts_with("usage: "), code == 2, "{err}");
        assert!(!err.contains("note: hidden"), "{err}");
        assert!(err.matches("export failed").count() <= 1, "{err}");
    }
    for (project, why) in [
        ("broken", "! no such macro"),
        ("biber", "biber is not installed: "),
    ] {
        let log = logged(&data(project));
        let last = log.last().expect("an entry");
        let message = last["message"].as_str().expect("a message");
        let said = message.strip_prefix("main.tex failed: ").expect(message);
        assert!(said.starts_with(why), "{message}");
        assert_eq!(last["actor"], "user");
    }
    assert!(dir.join("out/index.html").is_file());
    assert!(dir.join("out.html").is_file());
}

#[test]
fn mcp_serves_over_stdio_until_the_client_hangs_up() {
    let data = scratch("modes-mcp");
    let mut child = Command::new(env!("CARGO_BIN_EXE_maleficium-cli"))
        .arg("--data-dir")
        .arg(&data)
        .arg("--mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("maleficium-cli --mcp starts");
    let mut stdin = child.stdin.take().expect("piped stdin");
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-06-18","capabilities":{{}},"clientInfo":{{"name":"modes-test","version":"0"}}}}}}"#
    )
    .expect("initialize sent");
    let stdout = child.stdout.take().expect("piped stdout");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
        let _ = tx.send(read);
    });
    let reply = match rx.recv_timeout(DEADLINE) {
        Ok(read) => read.expect("a reply line"),
        Err(_) => {
            let _ = child.kill();
            panic!("no initialize reply within {DEADLINE:?}");
        }
    };
    let reply: serde_json::Value = serde_json::from_str(&reply).expect("the reply is JSON");
    assert_eq!(reply["id"], 1, "{reply}");
    assert!(reply["result"]["serverInfo"].is_object(), "{reply}");

    drop(stdin);
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("the server's status") {
            break status;
        }
        if start.elapsed() > DEADLINE {
            let _ = child.kill();
            panic!("the server did not exit within {DEADLINE:?} of stdin closing");
        }
        thread::sleep(Duration::from_millis(50));
    };
    assert!(status.success());
    let messages: Vec<_> = logged(&data).iter().map(|e| e["message"].clone()).collect();
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        messages,
        [
            format!("Maleficium {version} started"),
            "Agent connected: modes-test".to_owned(),
            "Agent left: modes-test".to_owned(),
        ]
    );
}
