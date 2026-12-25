//! Closing a window whose page does not answer, and a restart, which the page
//! asks for as the window closes.
//!
//! The page saves the open files before the window closes, so a close request
//! waits for the page. One that crashed or hangs never answers.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tauri::{Manager, Runtime, Window, WindowEvent};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

/// How long the page may take to say that it heard the request.
const PATIENCE: Duration = Duration::from_secs(5);
const QUIT: &str = "Quit Without Saving";

/// The close request that waits for the page's answer; 0 when none does.
static WAITING: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);

/// The page says that it heard the request to close.
#[tauri::command]
pub fn close_heard() {
    WAITING.store(0, Ordering::Relaxed);
}

/// Quits, then starts the app that is installed now with this one's arguments.
/// `AppHandle::restart` would skip `RunEvent::Exit`, which ends the hosting.
#[tauri::command]
pub fn restart<R: Runtime>(window: Window<R>) {
    // Nothing typed while the hosting ends would be saved.
    if let Err(e) = window.hide() {
        eprintln!("cannot hide the window: {e}");
    }
    window.app_handle().request_restart();
}

/// Asks whether to quit when the page does not answer a request to close. It
/// may only be busy, and still hold unsaved text.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if !matches!(event, WindowEvent::CloseRequested { .. }) {
        return;
    }
    let request = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    // An earlier request that still waits asks for both.
    let first = WAITING.compare_exchange(0, request, Ordering::Relaxed, Ordering::Relaxed);
    if first.is_err() {
        return;
    }
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    std::thread::spawn(move || {
        std::thread::sleep(PATIENCE);
        let waits = || WAITING.load(Ordering::Relaxed) == request;
        let Some(window) = app.get_webview_window(&label).filter(|_| waits()) else {
            return;
        };
        let pressed = app
            .dialog()
            .message(
                "The window does not answer. It saves and closes once it does. \
                 Quitting now loses any unsaved text.",
            )
            .title("Quit Without Saving?")
            .kind(MessageDialogKind::Warning)
            // Enter presses the first button and Escape the last: both wait on.
            .buttons(MessageDialogButtons::YesNoCancelCustom(
                "Wait".to_owned(),
                QUIT.to_owned(),
                "Cancel".to_owned(),
            ))
            .parent(&window)
            .blocking_show_with_result();
        if pressed == MessageDialogResult::Custom(QUIT.to_owned()) {
            // A page that answered meanwhile may be saving.
            let closed = if waits() {
                window.destroy()
            } else {
                window.close()
            };
            if let Err(e) = closed {
                eprintln!("cannot close the window: {e}");
            }
        }
        // The next request asks again.
        if waits() {
            WAITING.store(0, Ordering::Relaxed);
        }
    });
}
