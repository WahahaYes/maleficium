//! The operation contract over Tauri: `call` carries every JSON operation,
//! `blob` the raw-bytes ones, and `subscribe` streams the session's events.
//! The window is one attached client.

use mfw_service::Attached;
use mfw_service::api::{BlobRequest, Request, Response};
use mfw_service::session::SessionEvent;
use tauri::State;
use tauri::ipc::Channel;

/// Run one operation.
#[tauri::command(async)]
pub async fn call(window: State<'_, Attached>, req: Request) -> Result<Response, String> {
    window.call(req)
}

/// Run one raw-bytes operation: its bytes come back raw, not as JSON.
#[tauri::command(async)]
pub async fn blob(
    window: State<'_, Attached>,
    req: BlobRequest,
) -> Result<tauri::ipc::Response, String> {
    window.blob(req).map(tauri::ipc::Response::new)
}

/// Send every later session event down `channel`, until it closes or the
/// window subscribes again (after a reload).
#[tauri::command]
pub fn subscribe(window: State<'_, Attached>, channel: Channel<SessionEvent>) {
    let events = window.subscribe();
    std::thread::spawn(move || {
        for e in events {
            if channel.send(e).is_err() {
                break;
            }
        }
    });
}
