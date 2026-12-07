//! History byte reads: the desktop adapter over `core::history`. Record,
//! list, retention, and batch files run through the operation contract;
//! projects are named by their session root id and bytes come back raw.

use maleficium_core::Core;
use tauri::State;
use tauri::ipc::Response;

use maleficium_core::history;

/// The revision's exact bytes.
#[tauri::command]
pub fn history_get(
    cx: State<'_, Core>,
    root_id: String,
    rel: String,
    rev: String,
) -> Result<Response, String> {
    let rel = maleficium_core::fs::project_path(&rel)?;
    history::get(&cx, &root_id, rel, &rev)
        .map(Response::new)
        .ok_or_else(|| "revision unavailable".to_string())
}

/// Write the revision back to disk and return its bytes.
#[tauri::command]
pub fn history_restore(
    cx: State<'_, Core>,
    root_id: String,
    rel: String,
    rev: String,
) -> Result<Response, String> {
    let rel = maleficium_core::fs::project_path(&rel)?;
    history::restore(&cx, &root_id, rel, &rev)
        .map(Response::new)
        .ok_or_else(|| "revision unavailable".to_string())
}
