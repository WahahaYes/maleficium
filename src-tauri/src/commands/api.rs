//! One generic command over the core operation contract. Every JSON
//! operation runs through `dispatch`; the adapter adds nothing core cannot
//! own. All file IO, the index feed, and the file watcher live in core, so
//! no fs-scope grant is minted anymore (the plugin-fs watcher was its last
//! consumer). `blob` carries the raw-bytes operations. Streaming compiles
//! and raw history bytes stay dedicated until their services move into core.

use maleficium_core::Core;
use maleficium_core::api::{BlobRequest, Request, Response};
use tauri::State;

/// Run one core operation.
#[tauri::command(async)]
pub async fn core_request(cx: State<'_, Core>, req: Request) -> Result<Response, String> {
    maleficium_core::api::dispatch(&cx, req)
}

/// Read one blob: the bytes come back raw, not as JSON.
#[tauri::command(async)]
pub async fn blob(cx: State<'_, Core>, req: BlobRequest) -> Result<tauri::ipc::Response, String> {
    maleficium_core::api::blob(&cx, req).map(tauri::ipc::Response::new)
}
