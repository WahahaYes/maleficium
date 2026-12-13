//! Each mode of `maleficium-cli`, run as the built binary: what it prints
//! and the exit code it ends with.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Output, Stdio};

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_maleficium-cli"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("maleficium-cli runs")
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
    for mode in ["--mcp", "export <project-dir>", "--version", "--help"] {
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
    assert!(stderr(&out).starts_with("usage: maleficium-cli"));
}

#[test]
fn export_without_main_exits_2() {
    let out = cli(&["export", ".", "--out", "out"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("error: --main is required"));
}

#[test]
fn export_without_out_exits_2() {
    let out = cli(&["export", ".", "--main", "main.tex"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("error: --out is required"));
}

#[test]
fn export_with_an_unknown_argument_exits_2() {
    let out = cli(&["export", ".", "--main", "main.tex", "--out", "out", "--zip"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("error: unknown argument: --zip"));
}

#[test]
fn export_without_a_project_dir_exits_2() {
    let out = cli(&["export"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("error: missing <project-dir>"));
}

#[test]
fn mcp_serves_over_stdio_until_the_client_hangs_up() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_maleficium-cli"))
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
    let mut reply = String::new();
    BufReader::new(child.stdout.take().expect("piped stdout"))
        .read_line(&mut reply)
        .expect("a reply line");
    let reply: serde_json::Value = serde_json::from_str(&reply).expect("the reply is JSON");
    assert_eq!(reply["id"], 1, "{reply}");
    assert!(reply["result"]["serverInfo"].is_object(), "{reply}");

    drop(stdin);
    assert!(child.wait().expect("the server exits").success());
}
