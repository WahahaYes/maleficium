//! The operation contract over Tauri: `call` carries every JSON operation,
//! `blob` the raw-bytes ones, and `subscribe` streams the session's events.
//! The window is one attached client.

use mfw_service::api::{Json, Response};
use mfw_service::session::SessionEvent;
use tauri::State;
use tauri::ipc::Channel;

use crate::window::Main;

/// Run one operation.
#[tauri::command(async)]
pub async fn call(main: State<'_, Main>, req: Json) -> Result<Response, String> {
    main.run(|client| client.call(client.read(req)?)).await
}

/// Run one raw-bytes operation: its bytes come back raw, not as JSON.
#[tauri::command(async)]
pub async fn blob(main: State<'_, Main>, req: Json) -> Result<tauri::ipc::Response, String> {
    let bytes = main.run(|client| client.blob(client.read(req)?)).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Send how the session is and every later event down `channel`, until it closes or the
/// window closes or subscribes again (after a reload).
#[tauri::command(async)]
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
