//! The operation contract over Tauri: `call` carries every JSON operation,
//! `blob` the raw-bytes ones, and `subscribe` streams the session's events.
//! The window is one attached client.

use mfw_service::api::{BlobRequest, Request, Response};
use mfw_service::session::SessionEvent;
use tauri::State;
use tauri::ipc::Channel;

use crate::window::Main;

/// Run one operation.
#[tauri::command(async)]
pub async fn call(main: State<'_, Main>, req: Request) -> Result<Response, String> {
    main.client()?.call(req)
}

/// Run one raw-bytes operation: its bytes come back raw, not as JSON.
#[tauri::command(async)]
pub async fn blob(main: State<'_, Main>, req: BlobRequest) -> Result<tauri::ipc::Response, String> {
    main.client()?.blob(req).map(tauri::ipc::Response::new)
}

/// Send every later session event down `channel`, until it closes or the
/// window closes or subscribes again (after a reload).
#[tauri::command]
pub fn subscribe(main: State<'_, Main>, channel: Channel<SessionEvent>) -> Result<(), String> {
    let events = main.client()?.subscribe();
    std::thread::spawn(move || {
        for e in events {
            if channel.send(e).is_err() {
                break;
            }
        }
    });
    Ok(())
}
