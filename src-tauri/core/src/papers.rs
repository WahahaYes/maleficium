//! What the compile sequence calls on the papers side: [`prepare`] before
//! and after the engine, [`finished`] after the last successful run, and
//! [`diagnostics`] after every compile. None of them fails a compile: their
//! problems are lines through `say`.

use crate::Core;
use crate::proc::CancelToken;
use crate::widget_approval::ApprovalRequired;
use crate::widgets::poster::PosterFailure;
use crate::widgets::poster::cache;
use maleficium_structure::Severity;
use typed_path::Utf8UnixPath;

/// Which side of the engine a [`prepare`] runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// Before the first engine run: posters the last compile's widgets want.
    BeforeFirst,
    /// After a successful engine run: posters of the widgets it just wrote.
    AfterSuccess,
}

/// Whether the engine runs once more so the pdf shows the posters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rerun {
    No,
    Yes,
}

/// What a [`prepare`] did.
#[derive(Debug)]
pub struct Prepared {
    /// Always [`Rerun::No`] before the first run.
    pub rerun: Rerun,
    /// The widgets whose render gave no poster.
    pub failed: Vec<PosterFailure>,
}

/// What a finished compile tells its caller about the paper.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct PapersNotes {
    /// The custom runtimes the paper uses that wait for the user's approval.
    pub approvals: Vec<ApprovalRequired>,
    /// The widgets whose poster failed to render after the last run.
    pub posters_failed: Vec<PosterFailure>,
}

/// What the export would refuse about one widget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetDiagnostic {
    pub widget: String,
    pub message: String,
    pub severity: Severity,
}

/// Renders the posters the paper's widget list lacks and writes the poster
/// map. After a successful run it asks for a rerun when a poster rendered
/// or the map names other posters than the ones the engine just read (a
/// cached poster under a widget's new key renders nothing but changes the
/// map). One line says `rendering N posters` when more than one is new.
pub fn prepare(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    pass: Pass,
    cancel: &CancelToken,
    say: &mut dyn FnMut(String),
) -> Prepared {
    let done = cache::poster_pass(cx, root_id, main_rel, cancel, say);
    let rerun = match pass {
        Pass::AfterSuccess if done.rendered > 0 || done.map_changed => Rerun::Yes,
        Pass::AfterSuccess | Pass::BeforeFirst => Rerun::No,
    };
    Prepared {
        rerun,
        failed: done.failed,
    }
}

/// After the last successful run: rewrites the map from the new widget list,
/// collects the cache's garbage, and returns the runtimes the paper uses
/// that wait for the user's approval. Nothing when the paper does not read
/// (that failure is reported where the widgets are listed).
pub fn finished(
    cx: &Core,
    root_id: &str,
    main_rel: &Utf8UnixPath,
    say: &mut dyn FnMut(String),
) -> Vec<ApprovalRequired> {
    let Ok(paper) = crate::widgets::read(cx, root_id, main_rel) else {
        return Vec::new();
    };
    cache::after_compile(cx, root_id, main_rel, &paper, say);
    cache::approvals_needed(cx, root_id, &paper)
}

/// What the export would refuse about the compiled paper's widgets (their
/// sources and options) and about who owns a document param. Nothing when
/// the document has not compiled or its paper does not read.
pub fn diagnostics(cx: &Core, root_id: &str, main_rel: &Utf8UnixPath) -> Vec<WidgetDiagnostic> {
    let Ok(paper) = crate::widgets::read(cx, root_id, main_rel) else {
        return Vec::new();
    };
    crate::bundle::check_compiled(cx, root_id, main_rel, &paper)
        .into_iter()
        .chain(crate::param_owners::check_compiled(cx, root_id, &paper))
        .map(|(widget, message)| WidgetDiagnostic {
            widget,
            message,
            severity: Severity::Error,
        })
        .collect()
}
