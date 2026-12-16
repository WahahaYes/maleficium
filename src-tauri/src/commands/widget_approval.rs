//! The user's widget approval actions: approve a widget at the digest they
//! reviewed, revoke one, and switch a project's auto-approval. They are
//! dedicated desktop commands on purpose, outside the shared operation
//! contract, so nothing that dispatches `api::Request` (and no MCP tool)
//! can reach them. Reading status and reviewing go through the contract.

use maleficium_core::Core;
use maleficium_core::widget_approval::{
    self, RuntimeDecisionParams, WidgetApprovalStatus, WidgetApproveParams,
    WidgetAutoApproveParams, WidgetReview, WidgetRevokeParams,
};
use tauri::State;
use typed_path::Utf8UnixPathBuf;

fn log(cx: &Core, event: maleficium_events::BusEvent) {
    if let Err(e) = maleficium_core::eventlog::append(cx, std::slice::from_ref(&event)) {
        eprintln!("approval event not logged: {e}");
    }
}

/// Approve one widget at the digest shown for review; refused if its folder
/// changed since.
#[tauri::command(async)]
pub fn widget_approve(
    cx: State<'_, Core>,
    params: WidgetApproveParams,
) -> Result<WidgetApprovalStatus, String> {
    let status = widget_approval::approve(&cx, &params)?;
    if let Some(e) = widget_approval::approved_event(&params.root_id, &status) {
        log(&cx, e);
    }
    Ok(status)
}

/// Revoke one widget folder; returns its canonical root-relative path.
#[tauri::command(async)]
pub fn widget_revoke(cx: State<'_, Core>, params: WidgetRevokeParams) -> Result<String, String> {
    let path = widget_approval::revoke(&cx, &params)?;
    log(&cx, widget_approval::revoked_event(&params.root_id, &path));
    Ok(path)
}

/// Turn the project's auto-approval on or off.
#[tauri::command(async)]
pub fn widget_auto_approve(
    cx: State<'_, Core>,
    params: WidgetAutoApproveParams,
) -> Result<bool, String> {
    let on = widget_approval::set_auto_approve(&cx, &params)?;
    log(&cx, widget_approval::auto_event(&params.root_id, on));
    Ok(on)
}

/// Which custom runtime of a document the user reviews.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeReviewParams {
    pub root_id: String,
    #[serde(deserialize_with = "maleficium_core::fs::de::rel")]
    pub main_rel: Utf8UnixPathBuf,
    /// `<name>@<major>`.
    pub runtime: String,
}

/// Approve or revoke one custom runtime at the digest shown for review; refused
/// if its package changed since.
#[tauri::command(async)]
pub fn runtime_decide(
    cx: State<'_, Core>,
    params: RuntimeDecisionParams,
) -> Result<WidgetApprovalStatus, String> {
    let status = widget_approval::decide_runtime(&cx, &params)?;
    log(
        &cx,
        widget_approval::runtime_decided_event(&params.root_id, &params),
    );
    Ok(status)
}

/// One custom runtime's state and its files against the last decided content.
#[tauri::command(async)]
pub fn runtime_review(
    cx: State<'_, Core>,
    params: RuntimeReviewParams,
) -> Result<WidgetReview, String> {
    widget_approval::review_runtime(&cx, &params.root_id, &params.main_rel, &params.runtime)
}
