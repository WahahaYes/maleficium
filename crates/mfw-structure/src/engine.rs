//! Engine console → typed signals: where a run is, and which dependency a
//! failed run lacked and why.
//!
//! Reads the engine's own `note:`/`warning:`/`error:` lines and never the
//! TeX transcript it embeds between `=====` rules. Whether a file is in the
//! bundle is the caller's lookup.

use regex::Regex;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::patterns;

/// Why a compile could not get a dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum MissingReason {
    /// The bundle does not carry it.
    NotInBundle,
    /// A font the document names is not installed on this machine.
    SystemFont,
    /// A program the engine runs (e.g. biber) is not installed.
    ExternalTool,
    /// A package needs shell escape, which compiles never enable.
    ShellEscapeRequired,
}

/// The dependency a run lacked: a file, font, tool or package, by the name the
/// engine gives it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MissingDependency {
    pub file: String,
    pub reason: MissingReason,
}

impl MissingDependency {
    /// What the run lacked and what to do about it, for the user and for
    /// agents alike.
    pub fn text(&self) -> String {
        let file = &self.file;
        match self.reason {
            MissingReason::NotInBundle => missing_package_text(file),
            MissingReason::SystemFont => format!(
                "the font \"{file}\" is not installed on this computer: install it and compile again."
            ),
            MissingReason::ExternalTool if file == "biber" => String::from(
                "biber is not installed: this document's biblatex uses the biber backend. \
                 Install biber, or load biblatex with \\usepackage[backend=bibtex]{biblatex}, \
                 which needs no other program.",
            ),
            MissingReason::ExternalTool => format!(
                "{file} is not installed: the engine runs it to finish this document. \
                 Install {file} and compile again."
            ),
            MissingReason::ShellEscapeRequired => {
                format!("{file} needs shell escape, which compiles never enable.")
            }
        }
    }
}

/// Where a running compile is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum CompilePhase {
    /// Installing the TeX files, before the engine compiles.
    TexFiles,
    /// Building the LaTeX format from the TeX files.
    Format,
    /// A TeX pass; `detail` says why a rerun happened.
    Tex,
    /// BibTeX or an external bibliography tool (`detail` names it).
    Bibliography,
    /// Converting to PDF.
    Xdvipdfmx,
    /// Writing an output file (`detail` names it).
    Writing,
}

/// Where a console line says the compile is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineSignal {
    pub phase: CompilePhase,
    pub detail: Option<String>,
}

/// Where a compile line came from: the engine's two streams, or the app's
/// own status line about the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompileStream {
    Stdout,
    Stderr,
    Status,
}

/// One line of a running compile, with what the line says when it says
/// something typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileLine {
    pub stream: CompileStream,
    pub text: String,
    pub signal: Option<LineSignal>,
}

const TOOL_NOT_FOUND: &str = "error: No such file or directory (os error 2)";
const TRANSCRIPT_OPENS: &str = "its output follows:";

/// Extensions of TeX support files the bundle carries; a missing file with
/// any other extension is a project file, not a bundle gap.
const SUPPORT_EXTS: &[&str] = &[
    "sty", "cls", "clo", "def", "cfg", "fd", "ldf", "bst", "bbx", "cbx", "lbx", "dbx", "tfm", "vf",
    "pfb", "otf", "ttf", "map", "enc",
];

pub fn line_signal(text: &str) -> Option<LineSignal> {
    let phase = |phase, detail: Option<&str>| {
        Some(LineSignal {
            phase,
            detail: detail.map(str::to_string),
        })
    };
    if text.starts_with("note: generating format") {
        return phase(CompilePhase::Format, None);
    }
    if text.starts_with("note: Running TeX") {
        return phase(CompilePhase::Tex, None);
    }
    if let Some(m) = patterns::RERUN.captures(text) {
        return phase(CompilePhase::Tex, Some(&m[1]));
    }
    if text.starts_with("note: Running BibTeX") {
        return phase(CompilePhase::Bibliography, Some("bibtex"));
    }
    if let Some(m) = patterns::EXTERNAL_TOOL.captures(text) {
        return phase(CompilePhase::Bibliography, Some(&m[1]));
    }
    if text.starts_with("note: Running xdvipdfmx") {
        return phase(CompilePhase::Xdvipdfmx, None);
    }
    if let Some(m) = patterns::WRITING.captures(text) {
        return phase(CompilePhase::Writing, Some(&m[1]));
    }
    None
}

/// The engine's own lines: everything but the TeX transcript it embeds
/// between two `=====` rules after announcing it.
fn console_lines<S: AsRef<str>>(lines: &[S]) -> Vec<&str> {
    let mut out = Vec::new();
    let mut state = 0u8; // 0 console, 1 announced, 2 inside transcript
    for l in lines.iter().map(AsRef::as_ref) {
        let rule = !l.is_empty() && l.bytes().all(|b| b == b'=');
        match state {
            1 if rule => state = 2,
            2 if rule => state = 0,
            2 => {}
            _ => {
                if l.ends_with(TRANSCRIPT_OPENS) {
                    state = 1;
                }
                out.push(l);
            }
        }
    }
    out
}

fn first(lines: &[&str], re: &Regex) -> Option<String> {
    lines
        .iter()
        .find_map(|l| re.captures(l).map(|m| m[1].to_string()))
}

/// The font file a font miss names: a TFM, a font file fontspec loaded by
/// name, or the glyphs xdvipdfmx could not find. TeX wraps its lines at 79 columns, so a line is also read joined
/// to the next.
fn missing_font(lines: &[&str]) -> Option<String> {
    let joined = lines.windows(2).map(|w| format!("{}{}", w[0], w[1]));
    let with_ext = |name: String, ext: &str| {
        if name.contains('.') {
            name
        } else {
            format!("{name}.{ext}")
        }
    };
    lines
        .iter()
        .map(|l| l.to_string())
        .chain(joined)
        .find_map(|l| {
            if let Some(m) = patterns::TFM_MISSING.captures(&l) {
                return Some(with_ext(m[1].to_string(), "tfm"));
            }
            if let Some(m) = patterns::OTF_MISSING.captures(&l) {
                return Some(with_ext(m[1].to_string(), "otf"));
            }
            patterns::GLYPHS_MISSING
                .captures(&l)
                .map(|m| m[1].to_string())
        })
}

fn support_file(name: &str) -> bool {
    !name.contains('/')
        && name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| SUPPORT_EXTS.contains(&ext))
}

/// Which dependency a finished run lacked, from its console lines (both
/// streams, any order) and whether it exited 0. `None` for a success or an
/// ordinary document error. `in_bundle` says whether the bundle has a file.
pub fn missing_dependency<S: AsRef<str>>(
    lines: &[S],
    success: bool,
    in_bundle: &dyn Fn(&str) -> bool,
) -> Option<MissingDependency> {
    if success {
        return None;
    }
    let lines = console_lines(lines);
    let found = |file, reason| Some(MissingDependency { file, reason });
    if let Some(font) = first(&lines, &patterns::FONT_MISSING) {
        return found(font, MissingReason::SystemFont);
    }
    if let Some(pkg) = first(&lines, &patterns::SHELL_ESCAPE) {
        return found(pkg, MissingReason::ShellEscapeRequired);
    }
    if lines.iter().any(|l| l.trim() == TOOL_NOT_FOUND)
        && let Some(tool) = lines.iter().rev().find_map(|l| {
            patterns::EXTERNAL_TOOL
                .captures(l)
                .map(|m| m[1].to_string())
        })
    {
        return found(tool, MissingReason::ExternalTool);
    }
    first(&lines, &patterns::FILE_NOT_FOUND)
        .or_else(|| missing_font(&lines))
        .filter(|file| support_file(file) && !in_bundle(file))
        .and_then(|file| found(file, MissingReason::NotInBundle))
}

/// The one sentence for a package or other support file the pinned bundle does not carry:
/// the project folder is the only place it can come from.
pub fn missing_package_text(file: &str) -> String {
    format!(
        "{file} is not in the TeX bundle: add it to your project folder next to your main file."
    )
}
