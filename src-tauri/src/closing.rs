//! Closing the window, and what the app does then: it runs on, quits or
//! restarts.
//!
//! The page saves the open files before the window closes, so a close request
//! waits for the page, which may also keep the window. One that crashed or
//! hangs never answers.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, Runtime, Window, WindowEvent};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

/// How long the page may take to say that it heard the request.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long the page saves before it asks the user: `SAVES_MS` in
/// `quit.tauri.ts`.
const SAVES: Duration = Duration::from_secs(10);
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
    /// The last request, or the page's answer to it.
    since: Instant,
    next: Next,
    page: Page,
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    /// Not asked, or the user waits on.
    Idle,
    Asked,
    /// It saves the open files, or asks the user.
    Heard,
}

impl Closing {
    fn new(next: Next) -> Self {
        Self {
            since: Instant::now(),
            next,
            page: Page::Idle,
        }
    }

    fn turn(&mut self, page: Page) {
        self.since = Instant::now();
        self.page = page;
    }
}

static CLOSING: Mutex<Option<Closing>> = Mutex::new(None);

fn closing() -> MutexGuard<'static, Option<Closing>> {
    mfw_project::lock(&CLOSING)
}

/// Whether the window is about to close. One that is there for longer has a
/// question on show.
pub fn is_near() -> bool {
    closing().as_ref().is_some_and(|c| {
        let longest = if c.page == Page::Heard {
            SAVES
        } else {
            PATIENCE
        };
        c.since.elapsed() < longest
    })
}

/// What to do now that the window is closed.
pub fn done() -> Next {
    closing().take().map_or(Next::RunOn, |c| c.next)
}

/// The page says that it heard the request to close.
#[tauri::command]
pub fn close_heard() {
    if let Some(closing) = closing().as_mut() {
        closing.turn(Page::Heard);
    }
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
    // The new app opens its window once this one's is gone, and the right to
    // give the focus with it.
    mfw_cli::launch::allow_focus(None);
    close(&app, Next::Restart)
}

fn close<R: Runtime>(app: &AppHandle<R>, next: Next) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(crate::window::MAIN) else {
        crate::window::end(app);
        app.exit(0);
        return Ok(());
    };
    // A window that closes already does this then.
    closing().get_or_insert_with(|| Closing::new(next)).next = next;
    window.close().inspect_err(|_| close_kept())
}

/// Takes note of a request to close, and asks whether to close anyway when the
/// page does not answer. It may only be busy, and still hold unsaved text.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if !matches!(event, WindowEvent::CloseRequested { .. }) {
        return;
    }
    let request = {
        let mut closing = closing();
        let closing = closing.get_or_insert_with(|| Closing::new(Next::RunOn));
        // An earlier request that still waits asks for both.
        if closing.page == Page::Asked {
            return;
        }
        closing.turn(Page::Asked);
        closing.since
    };
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    std::thread::spawn(move || {
        std::thread::sleep(PATIENCE);
        // Not once the page answered, or the window closed and another opened.
        let waits = || {
            let closing = closing();
            closing
                .as_ref()
                .is_some_and(|c| c.page == Page::Asked && c.since == request)
        };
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
            // necro-allow rust/swallowed-error: either fails only once the app ends
            let _ = if waits() {
                window.destroy()
            } else {
                window.close()
            };
        }
        // The next request asks again.
        if let Some(closing) = closing().as_mut()
            && closing.page == Page::Asked
            && closing.since == request
        {
            closing.page = Page::Idle;
        }
    });
}
