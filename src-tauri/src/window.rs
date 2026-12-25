//! The app's one window.

use mfw_project::Dirs;
use mfw_project::dirs::path_hash;
use tauri::utils::config::WindowConfig;
use tauri::{AppHandle, Runtime, WebviewWindow, WebviewWindowBuilder};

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
    let window = WebviewWindowBuilder::from_config(app, &config)?;
    let window = if cfg!(target_os = "macos") {
        window.profile_identifier(path_hash(dirs.data()))
    } else {
        window.data_directory(dirs.data().join("webview"))
    };
    window.build()
}
