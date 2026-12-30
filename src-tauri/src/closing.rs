//! Closing the window, and what the app does then.
//!
//! The page saves the open files before the window closes, and keeps the window
//! when the user stays. One that crashed or hangs does neither, so a second
//! request to close asks the user here.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, Runtime, Window, WindowEvent};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

use crate::window::MAIN;

/// How long the page may take to save. Until then a second request is a double
/// click, and the window is about to close.
const SAVES: Duration = Duration::from_secs(2);
const CLOSE: &str = "Close Without Saving";

/// What the app does once the window is closed.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Next {
    /// It runs until nobody uses it.
    #[default]
    RunOn,
    Quit,
    Restart,
}

#[derive(Default)]
struct Closing {
    /// When the page was asked.
    since: Option<Instant>,
    next: Next,
}

static CLOSING: Mutex<Closing> = Mutex::new(Closing {
    since: None,
    next: Next::RunOn,
});

fn closing() -> MutexGuard<'static, Closing> {
    mfw_project::lock(&CLOSING)
}

/// Whether the window is about to close, or the app to end after it. One that is
/// there for longer has a question on show.
pub fn is_near() -> bool {
    closing().since.is_some_and(|since| since.elapsed() < SAVES)
}

/// What to do now that the window is closed.
pub fn done() -> Next {
    let mut closing = closing();
    if closing.next == Next::RunOn {
        closing.since = None;
    }
    closing.next
}

/// The page keeps the window: a file could not be saved, and the user stays.
#[tauri::command]
pub fn close_kept() {
    *closing() = Closing::default();
}

/// Closes the window, then ends the app, whoever else uses it, and starts the
/// one that is installed now when it `restarts`.
#[tauri::command]
pub fn quit<R: Runtime>(app: AppHandle<R>, restarts: bool) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(MAIN) else {
        app.exit(0);
        return Ok(());
    };
    closing().next = if restarts { Next::Restart } else { Next::Quit };
    window.close()
}

/// Takes note of a request to close, which Tauri passes on to the page.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if !matches!(event, WindowEvent::CloseRequested { .. }) {
        return;
    }
    let since = *closing().since.get_or_insert_with(Instant::now);
    if since.elapsed() < SAVES {
        return;
    }
    let closes = window.clone();
    window
        .dialog()
        .message("The open files are still being saved. Closing now loses the unsaved text.")
        .title("Close Without Saving?")
        .kind(MessageDialogKind::Warning)
        // Enter presses the first button and Escape the last: both wait on.
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            "Wait".to_owned(),
            CLOSE.to_owned(),
            "Cancel".to_owned(),
        ))
        .parent(window)
        .show_with_result(move |pressed| {
            if pressed == MessageDialogResult::Custom(CLOSE.to_owned()) {
                // necro-allow rust/swallowed-error: it fails only once the window is closed
                let _ = closes.destroy();
            }
        });
}
