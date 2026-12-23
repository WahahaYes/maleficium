//! Engine outputs of one main file, addressed by session root and
//! root-relative path. The outdir is derived here and never crosses the seam.

use crate::Core;
use crate::compile::JobStatus;
use maleficium_events::CompileFailure;
use typed_path::Utf8UnixPath;

use std::path::{Path, PathBuf};

use super::MainOutputs;
use ts_rs::TS;

/// Resolve a main file inside the root and derive where its outputs live.
pub fn outputs_of(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
) -> Result<MainOutputs, String> {
    let main = mfw_project::fs::resolve_in(&cx.project(root_id)?, main_rel.as_str())?;
    if !main.is_file() {
        return Err(format!("not a file: {}", main_rel));
    }
    super::main_outputs(cx.dirs().cache(), &main)
}

/// Where one main file's engine log lives: the engine's console output
/// (`error:`/`warning: file:line:` records plus the TeX transcript on
/// failure), written by the compile paths.
pub fn log_file(outdir: &Path, main_file: &str) -> PathBuf {
    let stem = main_file.strip_suffix(".tex").unwrap_or(main_file);
    outdir.join(format!("{}.engine.log", stem))
}

/// TeX's own transcript of the last pass (the engine runs with
/// `--keep-logs`): the only record of warnings such as undefined references,
/// which never reach the console of a successful compile.
pub fn tex_log_file(outdir: &Path, main_file: &str) -> PathBuf {
    let stem = main_file.strip_suffix(".tex").unwrap_or(main_file);
    outdir.join(format!("{}.log", stem))
}

fn log_path(o: &MainOutputs) -> PathBuf {
    log_file(&o.outdir, &o.main_file)
}

/// Keep a finished run's console output as the engine log. Best effort: a
/// failed write only costs the log, never the compile result.
pub fn write_engine_log(log: &Path, lines: &[String]) {
    if let Err(e) = std::fs::write(log, lines.join("\n")) {
        eprintln!("engine log not kept at {}: {e}", log.display());
    }
}

/// TeX's transcript of the last compile, empty when it left none.
pub fn tex_log(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<String, String> {
    let o = outputs_of(cx, root_id, main_rel)?;
    Ok(std::fs::read_to_string(tex_log_file(&o.outdir, &o.main_file)).unwrap_or_default())
}

/// The full engine log of the last compile.
pub fn engine_log(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<String, String> {
    let o = outputs_of(cx, root_id, main_rel)?;
    std::fs::read_to_string(log_path(&o)).map_err(|e| format!("log unavailable: {}", e))
}

/// The last `max_lines` lines of the engine log.
pub fn log_tail(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    max_lines: usize,
) -> Result<String, String> {
    let text = engine_log(cx, root_id, main_rel)?;
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines.max(1));
    Ok(lines[start..].join("\n"))
}

/// Where the main file's pdf is, and when and how large it was last
/// written: whoever compiled it (this app, an agent over MCP) changes it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutputStamp {
    pub path: String,
    pub mtime_ms: u64,
    pub bytes: u64,
}

/// The pdf's stamp, or `None` when no compile has left one.
pub fn output_stamp(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
) -> Result<Option<OutputStamp>, String> {
    let o = outputs_of(cx, root_id, main_rel)?;
    let pdf = o.outdir.join(&o.pdf_name);
    let Ok(meta) = std::fs::metadata(&pdf) else {
        return Ok(None);
    };
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        // Saturates: u64 milliseconds last 584 million years.
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    Ok(Some(OutputStamp {
        path: mfw_project::fs::path_url(&pdf)?,
        mtime_ms,
        bytes: meta.len(),
    }))
}

/// Why there is no pdf of `main_rel` to read.
pub(crate) fn no_pdf(main_rel: &Utf8UnixPath) -> String {
    format!("{main_rel} has no compiled pdf: compile it first")
}

/// The main file's compiled pdf, for a viewer; an error before any compile
/// left one.
pub fn output_pdf_bytes(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
) -> Result<Vec<u8>, String> {
    let o = outputs_of(cx, root_id, main_rel)?;
    std::fs::read(o.outdir.join(&o.pdf_name)).map_err(|_| no_pdf(main_rel))
}

/// Diagnostics [`output_info`] reports; the rest are counted.
const MAX_DIAGNOSTICS: usize = 100;

/// How a compile ended.
#[derive(Debug, Clone, PartialEq, serde::Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LastCompile {
    /// Never [`JobStatus::Running`].
    pub status: JobStatus,
    /// Why it left no pdf; `None` on success.
    pub failure: Option<CompileFailure>,
    /// The failure (or cancel) in a sentence; empty on success.
    pub message: String,
}

/// What the last compile of one main file left.
#[derive(Debug, Clone, serde::Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutputInfo {
    /// `None` when no compile has left a pdf.
    pub stamp: Option<OutputStamp>,
    /// Whether a previous compile left a pdf.
    pub fresh: bool,
    /// The pdf's absolute path, when there is one.
    pub pdf_path: Option<String>,
    pub diagnostics: crate::structure::Diagnostics,
    /// How this session's last compile ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last: Option<LastCompile>,
    /// The end of the engine log, when asked for and there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub log: Option<String>,
}

/// The outputs of `main_rel`, with the last `log_lines` lines of its engine
/// log. Before any compile there is nothing but `diagnostics` that say so.
pub fn output_info(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    log_lines: Option<usize>,
) -> Result<OutputInfo, String> {
    let o = outputs_of(cx, root_id, main_rel)?;
    let stamp = output_stamp(cx, root_id, main_rel)?;
    let pdf = o.outdir.join(&o.pdf_name);
    Ok(OutputInfo {
        fresh: stamp.is_some(),
        pdf_path: stamp
            .is_some()
            .then(|| mfw_project::fs::path_text(&pdf).map(str::to_string))
            .transpose()?,
        stamp,
        diagnostics: crate::structure::diagnostics(cx, root_id, main_rel, MAX_DIAGNOSTICS)?,
        last: crate::compile::last_outcome(cx, root_id, main_rel)?.map(|o| LastCompile {
            status: o.status,
            failure: o.failure,
            message: o.message,
        }),
        log: log_lines
            .filter(|_| log_path(&o).is_file())
            .map(|n| log_tail(cx, root_id, main_rel, n))
            .transpose()?,
    })
}

/// Remove the build artifacts of this main file's outdir; sources are never
/// there. Returns how many files went. A missing outdir is already clean.
pub fn clean_outputs(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Result<usize, String> {
    let o = outputs_of(cx, root_id, main_rel)?;
    let entries = match std::fs::read_dir(&o.outdir) {
        Ok(e) => e,
        Err(_) => return Ok(0),
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_file())
            && std::fs::remove_file(entry.path()).is_ok()
        {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(rel: &str) -> &Utf8UnixPath {
        Utf8UnixPath::new(rel)
    }

    fn main_tex() -> &'static Utf8UnixPath {
        path("main.tex")
    }

    fn project(cx: &Core, name: &str) -> (String, PathBuf) {
        let dir = mfw_project::test_scratch::dir(&format!("outputs-{}", name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("ch")).unwrap();
        std::fs::write(dir.join("main.tex"), "x").unwrap();
        let canon = dunce::canonicalize(&dir).unwrap();
        let id = format!("out-{}", name);
        cx.roots()
            .grant_root(&id, &canon.to_string_lossy())
            .unwrap();
        (id, canon)
    }

    #[test]
    fn outputs_live_in_the_app_cache_and_round_trip() {
        let cx = &Core::default();
        let (id, root) = project(cx, "rt");
        assert_eq!(clean_outputs(cx, &id, main_tex()).unwrap(), 0);
        assert!(engine_log(cx, &id, main_tex()).is_err());

        let o = outputs_of(cx, &id, main_tex()).unwrap();
        assert!(!o.outdir.starts_with(&root));
        std::fs::create_dir_all(o.outdir.join("keep")).unwrap();
        std::fs::write(o.outdir.join("main.pdf"), "%PDF").unwrap();
        std::fs::write(log_path(&o), "a\nb\nc").unwrap();
        assert_eq!(engine_log(cx, &id, main_tex()).unwrap(), "a\nb\nc");
        assert_eq!(log_tail(cx, &id, main_tex(), 2).unwrap(), "b\nc");

        assert_eq!(clean_outputs(cx, &id, main_tex()).unwrap(), 2);
        assert!(root.join("main.tex").is_file());
        let _ = std::fs::remove_dir_all(&o.outdir);
    }

    #[test]
    fn outputs_refuse_paths_outside_the_root() {
        let cx = &Core::default();
        let (id, _) = project(cx, "esc");
        let mut bads = mfw_project::test_scratch::escapes();
        bads.extend(["ch", "missing.tex", ""]);
        for bad in bads {
            assert!(output_info(cx, &id, path(bad), None).is_err(), "{}", bad);
            assert!(clean_outputs(cx, &id, path(bad)).is_err(), "{}", bad);
            assert!(engine_log(cx, &id, path(bad)).is_err(), "{}", bad);
        }
        assert!(clean_outputs(cx, "nope", main_tex()).is_err());
    }

    #[test]
    fn the_pdf_and_its_stamp_appear_with_the_first_compile_and_track_it() {
        let cx = &Core::default();
        let (id, _dir) = project(cx, "stamp");
        assert_eq!(output_stamp(cx, &id, main_tex()).unwrap(), None);
        assert_eq!(
            output_pdf_bytes(cx, &id, main_tex()).unwrap_err(),
            "main.tex has no compiled pdf: compile it first"
        );
        let none = output_info(cx, &id, main_tex(), Some(5)).unwrap();
        assert!(!none.fresh && !none.diagnostics.compiled);
        assert_eq!((none.stamp, none.pdf_path, none.log), (None, None, None));
        let o = outputs_of(cx, &id, main_tex()).unwrap();
        std::fs::create_dir_all(&o.outdir).unwrap();
        std::fs::write(o.outdir.join(&o.pdf_name), "%PDF-1").unwrap();
        assert_eq!(output_pdf_bytes(cx, &id, main_tex()).unwrap(), b"%PDF-1");
        let a = output_stamp(cx, &id, main_tex()).unwrap().unwrap();
        assert_eq!(a.bytes, 6);
        let want = mfw_project::fs::path_url(&o.outdir.join(&o.pdf_name)).unwrap();
        assert_eq!(a.path, want);
        std::fs::write(log_path(&o), "a\nb\nc").unwrap();
        let info = output_info(cx, &id, main_tex(), Some(2)).unwrap();
        assert!(info.fresh && info.diagnostics.compiled && info.last.is_none());
        assert_eq!(info.stamp.as_ref(), Some(&a));
        assert_eq!(info.log.as_deref(), Some("b\nc"));
        assert_eq!(
            PathBuf::from(info.pdf_path.unwrap()),
            o.outdir.join(&o.pdf_name)
        );
        std::fs::write(o.outdir.join(&o.pdf_name), "%PDF-1.7").unwrap();
        assert_ne!(output_stamp(cx, &id, main_tex()).unwrap().unwrap(), a);
        assert!(output_stamp(cx, &id, path("../escape.tex")).is_err());
        assert!(output_pdf_bytes(cx, &id, path("../escape.tex")).is_err());
        let _ = std::fs::remove_dir_all(&o.outdir);
    }
}
