//! The core operation contract over Tauri: every JSON operation runs
//! through `dispatch`, `blob` carries the raw-bytes operations, and
//! `subscribe` streams the session's events. The adapter adds nothing core
//! cannot own.

use maleficium_events::Actor;
use mfw_service::Service;
use mfw_service::api::{BlobRequest, Request, Response};
use mfw_service::session::SessionEvent;
use tauri::State;
use tauri::ipc::Channel;

/// Run one core operation for the user: the window is the one caller.
#[tauri::command(async)]
pub async fn core_request(cx: State<'_, Service>, req: Request) -> Result<Response, String> {
    mfw_service::api::dispatch(&cx, Actor::User, req)
}

/// Run one raw-bytes operation: its bytes come back raw, not as JSON.
#[tauri::command(async)]
pub async fn blob(
    cx: State<'_, Service>,
    req: BlobRequest,
) -> Result<tauri::ipc::Response, String> {
    mfw_service::api::blob(&cx, req).map(tauri::ipc::Response::new)
}

/// Send every later session event down `channel`, until it closes or this
/// webview subscribes again (after a reload).
#[tauri::command]
pub fn subscribe(cx: State<'_, Service>, webview: tauri::Webview, channel: Channel<SessionEvent>) {
    let events = cx.subscribe(webview.label());
    std::thread::spawn(move || {
        for e in events {
            if channel.send(e).is_err() {
                break;
            }
        }
    });
}
