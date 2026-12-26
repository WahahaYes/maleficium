//! Engine console → typed signals: the files a run fetched or failed to
//! fetch, and which dependency a failed run lacked and why.
//!
//! Reads the engine's own `note:`/`warning:`/`error:` lines and never the
//! TeX transcript it embeds between `=====` rules. Whether a file is in the
//! bundle is the caller's lookup against the bundle index.

use regex::Regex;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::patterns;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchOutcome {
    Fetched,
    Failed,
}

/// Why a compile could not get a dependency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum MissingReason {
    /// In the bundle but not cached, and there is no network to fetch it.
    NotCached,
    /// A fetch was attempted and failed (offline or server down).
    FetchFailed,
    /// The bundle does not carry it: fetching cannot help.
    NotInBundle,
    /// The bundle was never cached and cannot be reached.
    BundleUnreachable,
    /// The bundle location is not a bundle.
    BundleInvalid,
    /// Nothing is cached yet and there is no network to fetch with.
    CacheEmpty,
    /// The pinned bundle URL now resolves to a different digest.
    BundleChanged,
    /// A font the document names is not installed on this machine.
    SystemFont,
    /// A program the engine runs (e.g. biber) is not installed.
    ExternalTool,
    /// A package needs shell escape, which compiles never enable.
    ShellEscapeRequired,
}

/// The dependency a run lacked: a file, font, tool or package name where
/// the engine names one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MissingDependency {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub file: Option<String>,
    pub reason: MissingReason,
}

/// Where a running compile is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "kebab-case")]
pub enum CompilePhase {
    /// Trying the network for files the cache lacks.
    Connect,
    /// Nothing is cached yet: this compile downloads the TeX support files.
    FirstCompile,
    /// Building the LaTeX format from the bundle.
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

/// What one console line says, when it says something typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineSignal {
    Fetch {
        file: String,
        outcome: FetchOutcome,
    },
    Phase {
        phase: CompilePhase,
        detail: Option<String>,
    },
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

const BUNDLE_UNREACHABLE: &str =
    "this bundle isn't cached, and we couldn't get it from the internet";
const BUNDLE_INVALID: &str = "doesn't specify a valid bundle";
const FORMAT_INPUT_MISSING: &str = r#"failed to open input file "tectonic-format-latex.tex""#;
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
        Some(LineSignal::Phase {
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
    if let Some(m) = patterns::DOWNLOADING.captures(text) {
        return Some(LineSignal::Fetch {
            file: m[1].trim().to_string(),
            outcome: FetchOutcome::Fetched,
        });
    }
    patterns::FETCH_FAILED
        .captures(text)
        .map(|m| LineSignal::Fetch {
            file: m[1].to_string(),
            outcome: FetchOutcome::Failed,
        })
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
/// ordinary document error. `in_bundle` answers from the bundle index.
pub fn missing_dependency<S: AsRef<str>>(
    lines: &[S],
    success: bool,
    in_bundle: &dyn Fn(&str) -> bool,
) -> Option<MissingDependency> {
    if success {
        return None;
    }
    let lines = console_lines(lines);
    let has = |needle: &str| lines.iter().any(|l| l.contains(needle));
    let found = |file: Option<String>, reason| Some(MissingDependency { file, reason });
    if has(BUNDLE_UNREACHABLE) {
        return found(None, MissingReason::BundleUnreachable);
    }
    if has(BUNDLE_INVALID) {
        return found(None, MissingReason::BundleInvalid);
    }
    if has(FORMAT_INPUT_MISSING) {
        return found(None, MissingReason::CacheEmpty);
    }
    if let Some(font) = first(&lines, &patterns::FONT_MISSING) {
        return found(Some(font), MissingReason::SystemFont);
    }
    if let Some(pkg) = first(&lines, &patterns::SHELL_ESCAPE) {
        return found(Some(pkg), MissingReason::ShellEscapeRequired);
    }
    if lines.iter().any(|l| l.trim() == TOOL_NOT_FOUND)
        && let Some(tool) = lines.iter().rev().find_map(|l| {
            patterns::EXTERNAL_TOOL
                .captures(l)
                .map(|m| m[1].to_string())
        })
    {
        return found(Some(tool), MissingReason::ExternalTool);
    }
    let failed: Vec<String> = lines
        .iter()
        .filter_map(|l| patterns::FETCH_FAILED.captures(l).map(|m| m[1].to_string()))
        .collect();
    // TeX's own miss (a file or a font's metrics), or the engine's miss of a
    // file it reads directly (a format input).
    let missed = first(&lines, &patterns::FILE_NOT_FOUND)
        .or_else(|| missing_font(&lines))
        .or_else(|| first(&lines, &patterns::INPUT_UNOPENED));
    if let Some(file) = missed.as_ref().filter(|f| !in_bundle(f)) {
        return support_file(file).then(|| MissingDependency {
            file: Some(file.clone()),
            reason: MissingReason::NotInBundle,
        });
    }
    // A file TeX went on without may be why it failed later.
    let file = missed
        .filter(|f| failed.contains(f))
        .or_else(|| failed.first().cloned())?;
    found(Some(file), MissingReason::FetchFailed)
}

/// The one sentence for a package or class the pinned bundle does not carry:
/// the project folder is the only place it can come from.
pub fn missing_package_text(file: &str) -> String {
    format!(
        "{file} is not in the TeX bundle: add it to your project folder next to your main file."
    )
}

/// The offline reading of a failed online attempt: a bundle the engine
/// could not reach means nothing was cached; a file it could not fetch
/// means that file is not cached. Anything else passes through unchanged.
pub fn offline_reading(missing: MissingDependency) -> MissingDependency {
    let file = missing.file.clone();
    match missing.reason {
        MissingReason::BundleUnreachable => MissingDependency {
            file: None,
            reason: MissingReason::CacheEmpty,
        },
        MissingReason::FetchFailed => MissingDependency {
            file,
            reason: MissingReason::NotCached,
        },
        _ => missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUNDLE: &[&str] = &[
        "amsmath.sty",
        "booktabs.sty",
        "minted.sty",
        "fontspec.sty",
        "cmr17.tfm",
        "lmroman8-italic.otf",
        "cmmi10.pfb",
    ];

    fn in_bundle(f: &str) -> bool {
        BUNDLE.contains(&f)
    }

    fn verdict(console: &str, success: bool) -> Option<(Option<String>, MissingReason)> {
        let lines: Vec<&str> = console.lines().collect();
        missing_dependency(&lines, success, &in_bundle).map(|m| (m.file, m.reason))
    }

    fn file(f: &str, r: MissingReason) -> Option<(Option<String>, MissingReason)> {
        Some((Some(f.to_string()), r))
    }

    /// What the engine prints of a file it cannot download.
    fn no_network(file: &str) -> String {
        format!(
            "note: downloading {file}
warning: failure fetching \"{file}\" from network (1/3)
caused by: error sending request for url (https://data1b.fullyjustified.net/tlextras-2022.0r0.tar)
caused by: client error (Connect)
caused by: dns error
warning: open of input {file} failed
caused by: failed to download \"{file}\"; please check your network connection."
        )
    }

    const TRANSCRIPT: &str = "error: something bad happened inside XeTeX; its output follows:

===============================================================================
(main.tex
! ! LaTeX Error: File `booktabs.sty' not found..
\\@missingfileerror ...or: File `#1.#2' not found.}
No pages of output.
===============================================================================
error: the XeTeX engine had an unrecoverable error
caused by: halted on potentially-recoverable error as specified";

    /// The file TeX stopped at is named, whichever download failed first.
    #[test]
    fn a_miss_that_could_not_be_fetched_is_fetch_failed() {
        for before in ["", &no_network("amsmath.sty")] {
            let c = format!(
                "note: Running TeX ...
{before}
{}
error: main.tex:3: ! LaTeX Error: File `booktabs.sty' not found.
{TRANSCRIPT}",
                no_network("booktabs.sty")
            );
            assert_eq!(
                verdict(&c, false),
                file("booktabs.sty", MissingReason::FetchFailed)
            );
        }
    }

    const FONT_TRANSCRIPT: &str = "error: something bad happened inside XeTeX; its output follows:

===============================================================================
(main.tex (article.cls (size11.clo))
! Font OT1/cmr/m/n/17.28=cmr17 at 17.28pt not loadable: Metric (TFM) file or ins
talled font not found.
No pages of output.
===============================================================================
error: the XeTeX engine had an unrecoverable error
caused by: halted on potentially-recoverable error as specified";

    #[test]
    fn a_bundled_tfm_that_could_not_be_fetched_is_fetch_failed() {
        for miss in [
            "Font OT1/cmr/m/n/17.28=cmr17 at 17.28pt not loadable: Metric (TFM) file or installed font not found.",
            "! Font \\x=cmr17 scaled 1200 not loadable: Metric (TFM) file not found.",
            "! Font \\x=cmr17.tfm not loadable: Metric (TFM) file not found.",
        ] {
            let c = format!(
                "note: Running TeX ...
{}
error: main.tex:5: {miss}
{FONT_TRANSCRIPT}",
                no_network("cmr17.tfm")
            );
            assert_eq!(
                verdict(&c, false),
                file("cmr17.tfm", MissingReason::FetchFailed),
                "{miss}"
            );
        }
    }

    #[test]
    fn a_bundled_opentype_font_that_could_not_be_fetched_is_fetch_failed() {
        for miss in [
            "Font TU/lmr/m/it/8=[lmroman8-italic]:mapping=tex-text; at 8.0pt not loadable: Metric (TFM) file or installed font not found.",
            "! Font \\x=[lmroman8-italic.otf] not loadable: Metric (TFM) file or installed font not found.",
        ] {
            let c = format!(
                "note: Running TeX ...
{}
error: main.tex:90: {miss}
{FONT_TRANSCRIPT}",
                no_network("lmroman8-italic.otf")
            );
            assert_eq!(
                verdict(&c, false),
                file("lmroman8-italic.otf", MissingReason::FetchFailed),
                "{miss}"
            );
        }
    }

    #[test]
    fn bundled_glyphs_that_could_not_be_fetched_are_fetch_failed() {
        let c = no_network("cmmi10.pfb")
            + "
note: Running xdvipdfmx ...
warning: Tectonic unable to generate PK font \"cmmi10.pfb\" (dpi 600) on-the-fly
warning: Could not locate a virtual/physical font for TFM \"cmmi10\".
warning: >> This font is mapped to a physical font \"cmmi10.pfb\".
warning: >> Please check if kpathsea library can find this font: cmmi10.pfb
error: something bad happened inside xdvipdfmx; its output follows:

===============================================================================

===============================================================================
error: the xdvipdfmx engine had an unrecoverable error
caused by: Cannot proceed without .vf or \"physical\" font for PDF output...";
        assert_eq!(
            verdict(&c, false),
            file("cmmi10.pfb", MissingReason::FetchFailed)
        );
    }

    #[test]
    fn a_tfm_miss_wrapped_at_79_columns_is_read_whole() {
        let whole = "error: main.tex:5: Font OT1/cmr/m/n/17.28=cmr17 at 17.28pt not loadable: Metric (TFM) file or installed font not found.";
        for at in [40, 79] {
            let (a, b) = whole.split_at(at);
            let c = format!("{}\n{a}\n{b}\n{FONT_TRANSCRIPT}", no_network("cmr17.tfm"));
            assert_eq!(
                verdict(&c, false),
                file("cmr17.tfm", MissingReason::FetchFailed),
                "split at {at}"
            );
        }
    }

    #[test]
    fn a_font_the_bundle_lacks_is_not_fetchable() {
        let c = format!(
            "error: main.tex:2: ! Font \\x=nofontxyz not loadable: Metric (TFM) file or installed font not found.
{FONT_TRANSCRIPT}"
        );
        assert_eq!(
            verdict(&c, false),
            file("nofontxyz.tfm", MissingReason::NotInBundle)
        );
    }

    #[test]
    fn other_font_failures_are_document_errors() {
        for miss in [
            "! Font \\x=\"No Such Font\" not loadable: Metric (TFM) file or installed font not found.",
            "! Font \\x=\"[nosuch.otf]\" not loadable: Metric (TFM) file or installed font not found.",
            "! Font \\x=cmr17 not loadable: Bad metric (TFM) file.",
            "! Font \\x=cmr17 not loaded: Not enough room left.",
        ] {
            let c = format!("error: main.tex:2: {miss}\n{TRANSCRIPT}");
            assert_eq!(verdict(&c, false), None, "{miss}");
        }
        assert_eq!(verdict(FONT_TRANSCRIPT, false), None);
    }

    #[test]
    fn a_support_file_absent_from_the_index_is_not_in_bundle() {
        let c = format!(
            "note: Running TeX ...
error: main.tex:3: ! LaTeX Error: File `nonexistentpkgxyz.sty' not found.
{TRANSCRIPT}"
        );
        assert_eq!(
            verdict(&c, false),
            file("nonexistentpkgxyz.sty", MissingReason::NotInBundle)
        );
    }

    #[test]
    fn a_missing_project_file_is_a_document_error() {
        for f in ["chapters/gone.tex", "gone.tex", "fig.png"] {
            let c =
                format!("error: main.tex:9: ! LaTeX Error: File `{f}' not found.\n{TRANSCRIPT}");
            assert_eq!(verdict(&c, false), None, "{f}");
        }
    }

    #[test]
    fn unreachable_bundle_with_or_without_a_panic() {
        let pinned = "error: this bundle isn't cached, and we couldn't get it from the internet. Error: error sending request for url (https://data1b.fullyjustified.net/tlextras-2022.0r0.tar.index.gz)";
        let panic = "thread 'main' (290337) panicked at src/config.rs:154:18:
called `Result::unwrap()` on an `Err` value: this bundle isn't cached, and we couldn't get it from the internet. Error: error sending request for url (https://relay.fullyjustified.net/default_bundle_v33.tar.index.gz)";
        for c in [pinned, panic] {
            assert_eq!(
                verdict(c, false),
                Some((None, MissingReason::BundleUnreachable))
            );
        }
    }

    #[test]
    fn a_path_that_is_not_a_bundle_is_invalid() {
        let c = "error: `/nonexistent/path/bundle.tar` doesn't specify a valid bundle.";
        assert_eq!(
            verdict(c, false),
            Some((None, MissingReason::BundleInvalid))
        );
    }

    #[test]
    fn an_unfetched_format_input_is_named_and_the_first_means_an_empty_cache() {
        let run = |input: &str| {
            let c = format!(
                "note: generating format \"latex\"
{}
error: failed to open input file \"{input}\"",
                no_network(input)
            );
            let lines: Vec<&str> = c.lines().collect();
            missing_dependency(&lines, false, &|_| true).map(|m| (m.file, m.reason))
        };
        assert_eq!(
            run("tectonic-format-latex.tex"),
            Some((None, MissingReason::CacheEmpty))
        );
        assert_eq!(
            run("hyph-el-monoton.tex"),
            file("hyph-el-monoton.tex", MissingReason::FetchFailed)
        );
    }

    #[test]
    fn missing_system_font_names_the_font() {
        let c = format!(
            "warning: accessing absolute path `/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf`; build may not be reproducible in other environments
error: main.tex:4: Package fontspec Error: The font \"NoSuchFontXyz\" cannot be found.
For immediate help type H <return>
{TRANSCRIPT}"
        );
        assert_eq!(
            verdict(&c, false),
            file("NoSuchFontXyz", MissingReason::SystemFont)
        );
    }

    #[test]
    fn minted_without_shell_escape_names_the_package() {
        let c = format!(
            "warning: main.tex:3:
runsystem(mkdir -p _minted-main)...disabled.
error: main.tex:3: Package minted Error: You must invoke LaTeX with the -shell-escape flag.
See the minted package documentation for explanation.
{TRANSCRIPT}"
        );
        assert_eq!(
            verdict(&c, false),
            file("minted", MissingReason::ShellEscapeRequired)
        );
    }

    #[test]
    fn a_missing_external_tool_is_named_from_the_run_note() {
        let c = "note: Running TeX ...
note: Running external tool biber ...
error: No such file or directory (os error 2)";
        assert_eq!(
            verdict(c, false),
            file("biber", MissingReason::ExternalTool)
        );
    }

    #[test]
    fn a_failure_after_a_failed_fetch_names_that_file() {
        for error in [
            "error: the XeTeX engine had an unrecoverable error",
            "error: graphics.sty:105: Package graphics Error: No driver specified.",
        ] {
            let c = format!("{}\n{error}", no_network("graphics.cfg"));
            assert_eq!(
                verdict(&c, false),
                file("graphics.cfg", MissingReason::FetchFailed)
            );
        }
    }

    #[test]
    fn document_errors_and_successes_lack_nothing() {
        let c = format!("error: main.tex:3: Undefined control sequence.\n{TRANSCRIPT}");
        let transcript_only = TRANSCRIPT.replace("booktabs", "amsmath");
        assert_eq!(verdict(&c.replace("booktabs", "amsmath"), false), None);
        assert_eq!(verdict(&transcript_only, false), None);
        let retried = "warning: failure fetching \"x.sty\" from network (1/3)
caused by: failed to download \"x.sty\"; please check your network connection.";
        assert_eq!(verdict(retried, true), None);
    }

    #[test]
    fn line_signals_mark_fetches_and_skip_retries() {
        assert_eq!(
            line_signal("note: downloading tectonic-format-latex.tex"),
            Some(LineSignal::Fetch {
                file: "tectonic-format-latex.tex".into(),
                outcome: FetchOutcome::Fetched
            })
        );
        assert_eq!(
            line_signal(
                "caused by: failed to download \"booktabs.sty\"; please check your network connection."
            ),
            Some(LineSignal::Fetch {
                file: "booktabs.sty".into(),
                outcome: FetchOutcome::Failed
            })
        );
        assert_eq!(
            line_signal("warning: failure fetching \"booktabs.sty\" from network (1/3)"),
            None
        );
    }

    #[test]
    fn a_failed_online_attempt_reads_as_offline() {
        let failed = |file: Option<&str>, reason| MissingDependency {
            file: file.map(str::to_string),
            reason,
        };
        assert_eq!(
            offline_reading(failed(None, MissingReason::BundleUnreachable)),
            failed(None, MissingReason::CacheEmpty)
        );
        assert_eq!(
            offline_reading(failed(Some("booktabs.sty"), MissingReason::FetchFailed)),
            failed(Some("booktabs.sty"), MissingReason::NotCached)
        );
        assert_eq!(
            offline_reading(failed(Some("nope.sty"), MissingReason::NotInBundle)),
            failed(Some("nope.sty"), MissingReason::NotInBundle)
        );
    }

    #[test]
    fn line_signals_mark_every_phase_of_a_real_run() {
        let phase = |p, d: Option<&str>| {
            Some(LineSignal::Phase {
                phase: p,
                detail: d.map(str::to_string),
            })
        };
        let run = [
            (
                "note: generating format \"latex\"",
                phase(CompilePhase::Format, None),
            ),
            ("note: Running TeX ...", phase(CompilePhase::Tex, None)),
            (
                "note: Running BibTeX on main.aux ...",
                phase(CompilePhase::Bibliography, Some("bibtex")),
            ),
            (
                "note: Rerunning TeX because bibtex was run ...",
                phase(CompilePhase::Tex, Some("bibtex was run")),
            ),
            (
                "note: Rerunning TeX because \"main.aux\" changed ...",
                phase(CompilePhase::Tex, Some("\"main.aux\" changed")),
            ),
            (
                "note: Running external tool biber ...",
                phase(CompilePhase::Bibliography, Some("biber")),
            ),
            (
                "note: Running xdvipdfmx ...",
                phase(CompilePhase::Xdvipdfmx, None),
            ),
            (
                "note: Writing `/tmp/x/out/main.pdf` (32.79 KiB)",
                phase(CompilePhase::Writing, Some("main.pdf")),
            ),
            (
                "note: Skipped writing 3 intermediate files (use --keep-intermediates to keep them)",
                None,
            ),
            (
                "note: \"version 2\" Tectonic command-line interface activated",
                None,
            ),
        ];
        for (text, want) in run {
            assert_eq!(line_signal(text), want, "{text}");
        }
    }
}
