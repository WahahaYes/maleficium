//! Closing the window, and what the app does then: it runs on, quits or
//! restarts.
//!
//! The page saves the open files before the window closes, so a close request
//! waits for the page, which may also keep the window. One that crashed or
//! hangs never answers.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, Runtime, Window, WindowEvent};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

/// How long the page may take to say that it heard the request.
const PATIENCE: Duration = Duration::from_secs(5);
const CLOSE: &str = "Close Without Saving";

/// What the app does once the window is closed.
#[derive(Clone, Copy, PartialEq)]
pub enum Next {
    /// It runs until nobody uses it.
    RunOn,
    Quit,
    Restart,
}

/// The window is asked to close, and the page has not kept it.
struct Closing {
    since: Instant,
    next: Next,
}

static CLOSING: Mutex<Option<Closing>> = Mutex::new(None);

fn closing() -> MutexGuard<'static, Option<Closing>> {
    CLOSING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the window is about to close. One that is still there after
/// [`PATIENCE`] has a question on show.
pub fn is_near() -> bool {
    let closing = closing();
    closing
        .as_ref()
        .is_some_and(|c| c.since.elapsed() < PATIENCE)
}

/// What to do now that the window is closed.
pub fn done() -> Next {
    closing().take().map_or(Next::RunOn, |c| c.next)
}

/// The close request that waits for the page's answer; 0 when none does.
static WAITING: AtomicU64 = AtomicU64::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);

/// The page says that it heard the request to close.
#[tauri::command]
pub fn close_heard() {
    WAITING.store(0, Ordering::Relaxed);
}

/// The page keeps the window: a file could not be saved, and the user stays.
#[tauri::command]
pub fn close_kept() {
    *closing() = None;
}

/// Closes the window, then ends the app, whoever else uses it.
#[tauri::command]
pub fn quit<R: Runtime>(app: AppHandle<R>) -> tauri::Result<()> {
    close(&app, Next::Quit)
}

/// Closes the window, ends the app and starts the one that is installed now.
#[tauri::command]
pub fn restart<R: Runtime>(app: AppHandle<R>) -> tauri::Result<()> {
    close(&app, Next::Restart)
}

fn close<R: Runtime>(app: &AppHandle<R>, next: Next) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(crate::window::MAIN) else {
        app.exit(0);
        return Ok(());
    };
    // A window that closes already does this then.
    let since = Instant::now();
    closing().get_or_insert(Closing { since, next }).next = next;
    window.close().inspect_err(|_| close_kept())
}

/// Takes note of a request to close, and asks whether to close anyway when the
/// page does not answer. It may only be busy, and still hold unsaved text.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if !matches!(event, WindowEvent::CloseRequested { .. }) {
        return;
    }
    closing().get_or_insert_with(|| Closing {
        since: Instant::now(),
        next: Next::RunOn,
    });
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
                 Closing it now loses any unsaved text.",
            )
            .title("Close Without Saving?")
            .kind(MessageDialogKind::Warning)
            // Enter presses the first button and Escape the last: both wait on.
            .buttons(MessageDialogButtons::YesNoCancelCustom(
                "Wait".to_owned(),
                CLOSE.to_owned(),
                "Cancel".to_owned(),
            ))
            .parent(&window)
            .blocking_show_with_result();
        if pressed == MessageDialogResult::Custom(CLOSE.to_owned()) {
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
