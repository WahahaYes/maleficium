//! SyncTeX queries against explicit session roots. The one implementation:
//! the Tauri command and the MCP tool are thin adapters over it. Callers name
//! a main file and a source file by root-relative path; the pdf and outdir
//! are derived here, and results cross back as root-relative paths.

use crate::Core;
use mfw_project::proc::{self, CancelToken, ChildSpec, Ended, Stream};
use typed_path::{Utf8UnixPath, Utf8UnixPathBuf};

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use ts_rs::TS;

/// Forward result: the pdf page for a source line, `None` on no match.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ForwardHit {
    pub page: Option<u32>,
}

/// Inverse result: the source line for a pdf position. `rel_path` is `None`
/// when the hit lies outside the root; `line` is `None` on no match.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InverseHit {
    #[ts(as = "Option<String>")]
    pub rel_path: Option<Utf8UnixPathBuf>,
    pub line: Option<u32>,
}

/// A validated query: the sidecar runs inside `outdir` against `pdf_name`.
struct Query {
    root: PathBuf,
    main_dir: PathBuf,
    outdir: PathBuf,
    pdf_name: String,
}

/// Resolve the main file inside the root and require its compiled output.
fn query_for(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<Query, String> {
    let root = cx.roots().get(root_id)?;
    let out = super::outputs_of(cx, root_id, main_rel)?;
    if !out.outdir.join(&out.pdf_name).is_file() {
        return Err(format!("no compiled output for {}", main_rel));
    }
    Ok(Query {
        root,
        main_dir: out.dir,
        outdir: out.outdir,
        pdf_name: out.pdf_name,
    })
}

/// How long one query may run before it is killed.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The engine's `synctex` subcommand run in `dir`: its last 500 stdout
/// lines, newest first.
fn run_sidecar(cx: &Core, dir: &Path, args: &[String]) -> Result<String, String> {
    let engine = cx.engine();
    let mut spec = ChildSpec::new(engine.require_exe()?, dir);
    spec.args = std::iter::once("synctex".into())
        .chain(args.iter().map(Into::into))
        .collect();
    spec.precheck = engine.precheck.clone();
    let mut lines = Vec::new();
    let ended = proc::run(&spec, TIMEOUT, &CancelToken::new(), &mut |stream, line| {
        if stream == Stream::Stdout {
            lines.push(line.to_string());
        }
    });
    match ended {
        Ended::Exited(_) => Ok(lines
            .iter()
            .rev()
            .take(500)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")),
        Ended::TimedOut | Ended::Cancelled => Err(format!(
            "the SyncTeX query took longer than {}s and was stopped",
            TIMEOUT.as_secs()
        )),
        Ended::SpawnFailed(e) => Err(e),
        Ended::Updated(_) => Err(String::from(proc::UPDATED)),
    }
}

/// First `<key>:<value>` line's trimmed value.
fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .map(str::trim)
}

fn parse_forward(text: &str) -> ForwardHit {
    if text.contains("no_match") || text.contains("No tag for") || text == "{}" {
        return ForwardHit { page: None };
    }
    let page = field(text, "Page").and_then(|v| v.parse::<u32>().ok());
    ForwardHit {
        page: page.map(|p| p.max(1)),
    }
}

/// Map an `Input:` path to a root-relative one. Relative inputs resolve
/// against the main file's directory, where the engine ran.
fn rel_in_root(root: &Path, main_dir: &Path, input: &str) -> Option<String> {
    let p = Path::new(input);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        main_dir.join(p)
    };
    let canon = dunce::canonicalize(&abs).ok()?;
    mfw_project::fs::rel_to(root, &canon)
        .ok()
        .map(|r| r.into_string())
}

fn parse_inverse(text: &str, root: &Path, main_dir: &Path) -> InverseHit {
    InverseHit {
        rel_path: (field(text, "Input").and_then(|i| rel_in_root(root, main_dir, i)))
            .map(Utf8UnixPathBuf::from),
        line: field(text, "Line").and_then(|v| v.parse::<u32>().ok()),
    }
}

/// Forward (editor → PDF): the page showing `line` of `tex_rel`.
pub fn forward(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    tex_rel: &Utf8UnixPath,
    line: u32,
) -> Result<ForwardHit, String> {
    let q = query_for(cx, root_id, main_rel)?;
    let tex = mfw_project::fs::resolve_in(&cx.project(root_id)?, tex_rel.as_str())?;
    // CWD=outdir with the bare pdf name: an absolute `-o` resolves the `-i`
    // tag against the wrong file table. The gz stores absolute Input paths.
    let text = run_sidecar(
        cx,
        &q.outdir,
        &[
            "view".to_string(),
            "-i".to_string(),
            format!("{}:1:{}", line, tex.to_string_lossy()),
            "-o".to_string(),
            q.pdf_name,
        ],
    )?;
    Ok(parse_forward(&text))
}

/// Inverse (PDF → editor): the source line at a position on `page`.
pub fn inverse(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    page: u32,
    x: f32,
    y: f32,
) -> Result<InverseHit, String> {
    let q = query_for(cx, root_id, main_rel)?;
    // The tool resolves `<pdf>.synctex.gz` relative to CWD.
    let text = run_sidecar(
        cx,
        &q.outdir,
        &[
            "edit".to_string(),
            "-o".to_string(),
            format!("{}:{}:{}:{}", page, x, y, q.pdf_name),
        ],
    )?;
    Ok(parse_inverse(&text, &q.root, &q.main_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant_tmp(cx: &Core, name: &str) -> (String, PathBuf) {
        let dir = mfw_project::test_scratch::dir(&format!("sync-{}", name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let canon = dunce::canonicalize(&dir).unwrap();
        let id = format!("sync-{}", name);
        cx.roots()
            .grant_root(&id, &canon.to_string_lossy())
            .unwrap();
        (id, canon)
    }

    #[test]
    fn query_requires_a_compiled_main_inside_the_root() {
        let cx = &Core::default();
        let (id, root) = grant_tmp(cx, "query");
        std::fs::write(root.join("main.tex"), "x").unwrap();
        for bad in mfw_project::test_scratch::escapes() {
            assert!(query_for(cx, &id, Utf8UnixPath::new(bad)).is_err(), "{bad}");
        }
        assert!(query_for(cx, &id, Utf8UnixPath::new("missing.tex")).is_err());
        assert!(query_for(cx, "unknown-root", Utf8UnixPath::new("main.tex")).is_err());
        let err = query_for(cx, &id, Utf8UnixPath::new("main.tex"))
            .err()
            .unwrap();
        assert!(err.contains("no compiled output"), "{}", err);

        let out = crate::outputs_of(cx, &id, Utf8UnixPath::new("main.tex")).unwrap();
        std::fs::create_dir_all(&out.outdir).unwrap();
        std::fs::write(out.outdir.join(&out.pdf_name), "%PDF").unwrap();
        let mut bads = mfw_project::test_scratch::escapes();
        bads.push("missing.tex");
        #[cfg(unix)]
        {
            let outside = mfw_project::test_scratch::dir("sync-query-outside.tex");
            std::fs::write(&outside, "x").unwrap();
            std::os::unix::fs::symlink(&outside, root.join("link.tex")).unwrap();
            bads.push("link.tex");
        }
        let ask = |rel| {
            forward(
                cx,
                &id,
                Utf8UnixPath::new("main.tex"),
                Utf8UnixPath::new(rel),
                1,
            )
        };
        let no_engine = ask("main.tex").unwrap_err();
        for bad in bads {
            assert_ne!(ask(bad).unwrap_err(), no_engine, "{bad} reached the engine");
        }
    }

    #[test]
    fn forward_parse_matches_the_tool_output() {
        let hit = "SyncTeX result begin\nOutput:/x/main.pdf\nPage:3\nx:1.0\nSyncTeX result end";
        assert_eq!(parse_forward(hit), ForwardHit { page: Some(3) });
        assert_eq!(parse_forward("Page: 0\n"), ForwardHit { page: Some(1) });
        assert_eq!(parse_forward("synctex_no_match"), ForwardHit { page: None });
        assert_eq!(
            parse_forward("No tag for main.tex"),
            ForwardHit { page: None }
        );
        assert_eq!(parse_forward("{}"), ForwardHit { page: None });
        assert_eq!(parse_forward("Page:abc"), ForwardHit { page: None });
    }

    #[test]
    fn inverse_parse_returns_root_relative_paths() {
        let cx = &Core::default();
        let (_, root) = grant_tmp(cx, "inv");
        std::fs::create_dir_all(root.join("ch")).unwrap();
        std::fs::write(root.join("ch/a.tex"), "x").unwrap();
        let abs = root.join("ch/a.tex");
        let text = format!("Line:7\nInput:{}\n", abs.display());
        assert_eq!(
            parse_inverse(&text, &root, &root),
            InverseHit {
                rel_path: Some("ch/a.tex".into()),
                line: Some(7)
            }
        );
        let rel = parse_inverse("Input:./ch/a.tex\nLine:2", &root, &root);
        assert_eq!(rel.rel_path.as_deref(), Some(Utf8UnixPath::new("ch/a.tex")));
        let outside = parse_inverse("Input:/etc/hostname\nLine:1", &root, &root);
        assert_eq!(
            outside,
            InverseHit {
                rel_path: None,
                line: Some(1)
            }
        );
        assert_eq!(
            parse_inverse("", &root, &root),
            InverseHit {
                rel_path: None,
                line: None
            }
        );
    }
}
