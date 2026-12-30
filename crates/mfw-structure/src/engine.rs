//! Engine console → typed signals: where a run is, and which dependency a
//! failed run lacked and why.
//!
//! Reads the engine's own `note:`, `warning:` and `error:` lines.

use regex::Regex;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::patterns;

/// Why a compile could not get a dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum MissingReason {
    /// Neither the project nor the TeX files have it.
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

const TOOL_NOT_FOUND: &str = "error: No such file or directory (os error 2)";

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

/// Which dependency a run that failed lacked, from the lines it printed. `None`
/// for an ordinary error in the document.
pub fn missing_dependency(lines: &[String]) -> Option<MissingDependency> {
    let first = |re: &Regex| {
        let mut found = lines.iter().filter_map(|l| re.captures(l));
        found.next().map(|m| m[1].to_owned())
    };
    // The last one that ran is the one that is not there.
    let tool = || {
        lines.iter().find(|l| l.trim() == TOOL_NOT_FOUND)?;
        let mut ran = lines.iter().rev();
        ran.find_map(|l| Some(patterns::EXTERNAL_TOOL.captures(l)?[1].to_owned()))
    };
    let lacks = |file: Option<String>, reason| file.map(|file| MissingDependency { file, reason });
    lacks(first(&patterns::FONT_MISSING), MissingReason::SystemFont)
        .or_else(|| {
            let package = first(&patterns::SHELL_ESCAPE);
            lacks(package, MissingReason::ShellEscapeRequired)
        })
        .or_else(|| lacks(tool(), MissingReason::ExternalTool))
        .or_else(|| lacks(first(&patterns::FILE_NOT_FOUND), MissingReason::NotInBundle))
        .or_else(|| lacks(first(&patterns::GLYPHS_MISSING), MissingReason::NotInBundle))
}

/// The one sentence for a file that LaTeX did not find.
pub fn missing_package_text(file: &str) -> String {
    let mut text = format!("neither the project nor the TeX files have {file}");
    if file.ends_with(".sty") || file.ends_with(".cls") {
        text.push_str(": add it to the folder of your main file");
    }
    text
}
