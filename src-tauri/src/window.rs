//! The app's one window.

use mfw_project::Dirs;
use mfw_project::dirs::path_hash;
use tauri::utils::config::WindowConfig;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Runtime, Url, WebviewWindow, WebviewWindowBuilder};

/// Opens the main window. What its page stores is `dirs`' own: a folder in the
/// data folder, and on macOS, where WebKit picks the place, a profile named
/// for the data folder.
pub fn open_main<R: Runtime>(app: &AppHandle<R>, dirs: &Dirs) -> tauri::Result<WebviewWindow<R>> {
    let config = WindowConfig {
        label: "main".to_owned(),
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
/// system's own program for it. The app opens no window.
fn open_outside<R: Runtime>(url: &Url) -> NewWindowResponse<R> {
    if matches!(url.scheme(), "http" | "https" | "mailto")
        && let Err(e) = open::that_detached(url.as_str())
    {
        eprintln!("cannot open {url}: {e}");
    }
    NewWindowResponse::Deny
}
