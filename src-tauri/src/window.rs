//! The app's one window.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use mfw_project::Dirs;
use mfw_project::dirs::path_hash;
use tauri::utils::config::WindowConfig;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Runtime, Url, WebviewWindow, WebviewWindowBuilder};

pub const MAIN: &str = "main";

/// Opens the main window. What its page stores is `dirs`' own: a folder in the
/// data folder, and on macOS, where WebKit picks the place, a profile named
/// for the data folder.
pub fn open_main<R: Runtime>(app: &AppHandle<R>, dirs: &Dirs) -> tauri::Result<WebviewWindow<R>> {
    let config = WindowConfig {
        label: MAIN.to_owned(),
        title: "Maleficium".to_owned(),
        width: 800.0,
        height: 600.0,
        maximized: true,
        browser_accelerator_keys: false,
        ..WindowConfig::default()
    };
    let window =
        WebviewWindowBuilder::from_config(app, &config)?.on_new_window(|url, _| open_outside(&url));
    let window = if cfg!(target_os = "macos") {
        window.profile_identifier(path_hash(dirs.data()))
    } else {
        window.data_directory(dirs.data().join("webview"))
    };
    window.build()
}

/// Opens a web or mail address that a page asks a new window for in the
/// system's own program for it, at most one a second: on Windows and macOS a
/// script may ask without a click. The app opens no window.
fn open_outside<R: Runtime>(url: &Url) -> NewWindowResponse<R> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if matches!(url.scheme(), "http" | "https" | "mailto") {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            *last = Some(Instant::now());
            // A quote, which a mail address may hold, ends an argument on Windows.
            let url = url.as_str().replace('"', "%22");
            tauri::async_runtime::spawn_blocking(move || {
                if let Err(e) = open::that_detached(&url) {
                    eprintln!("cannot open {url}: {e}");
                }
            });
        }
    }
    NewWindowResponse::Deny
}

/// Brings the main window to the front, and says whether there is one. `token`
/// is a launch's permission from the desktop to take the focus.
pub fn show_main<R: Runtime>(app: &AppHandle<R>, token: Option<String>) -> bool {
    let window = app.get_webview_window(MAIN);
    window.is_some_and(|window| raise(window, token).is_ok())
}

/// GTK's own calls, since tao does not focus a window that is still minimized.
/// Without a token a Wayland desktop may only say that the window is ready.
#[cfg(target_os = "linux")]
fn raise<R: Runtime>(window: WebviewWindow<R>, token: Option<String>) -> tauri::Result<()> {
    use gtk::prelude::{GtkWindowExt, WidgetExt};

    window.clone().run_on_main_thread(move || {
        let Ok(window) = window.gtk_window() else {
            return;
        };
        window.show_all();
        window.deiconify();
        if let Some(token) = token {
            window.set_startup_id(&token);
        }
        window.present();
    })
}

#[cfg(not(target_os = "linux"))]
fn raise<R: Runtime>(window: WebviewWindow<R>, _: Option<String>) -> tauri::Result<()> {
    window.show()?;
    window.unminimize()?;
    window.set_focus()
}
