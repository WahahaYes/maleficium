//! The app's one window, which opens and closes while the app runs.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use mfw_project::dirs::path_hash;
use mfw_project::lock;
use mfw_service::{Attached, ClientKind, Service};
use tauri::utils::config::WindowConfig;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Runtime, Url, WebviewWindow, WebviewWindowBuilder};

use crate::closing;

pub const MAIN: &str = "main";

/// What the main window is to the rest of the app.
pub struct Main {
    service: Service,
    /// The session's client, with the page's unsaved texts and projects. There
    /// from before the window opens until [`closed`].
    client: Mutex<Option<Attached>>,
    /// Held to show the window, so that two launches do not both open one. The
    /// main thread never waits for it, since opening waits for the main thread.
    showing: Mutex<()>,
}

impl Main {
    pub fn new(service: Service) -> Self {
        Self {
            service,
            client: Mutex::default(),
            showing: Mutex::default(),
        }
    }

    /// The window as a client of the session.
    pub fn client(&self) -> Result<Attached, String> {
        let client = lock(&self.client).clone();
        client.ok_or_else(|| "the window is closed".to_owned())
    }

    /// Runs a call of the window's on a thread of its own, as it may take long
    /// and the runtime's workers are few.
    pub async fn run<T: Send + 'static>(
        &self,
        call: impl FnOnce(Attached) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let client = self.client()?;
        tauri::async_runtime::spawn_blocking(move || call(client))
            .await
            .map_err(|e| e.to_string())?
    }
}

/// Brings the main window to the front, opening it when there is none, and says
/// whether it could: not one that is about to close. `token` is its permission
/// from the desktop to take the focus. An error says why the window cannot open.
///
/// Not for the main thread, which opens the window meanwhile.
pub fn show(app: &AppHandle, token: String) -> Result<bool, String> {
    let main = app.state::<Main>();
    let _showing = lock(&main.showing);
    if closing::is_near() {
        return Ok(false);
    }
    if main.client().is_err() {
        *lock(&main.client) = Some(main.service.attach(ClientKind::Window, "window"));
        dock(app, true);
        if let Err(e) = build(app, &main.service) {
            closed(app);
            return Err(format!("cannot open the window: {e}"));
        }
    }
    let window = app.get_webview_window(MAIN);
    Ok(window.is_some_and(|window| raise(window, token).is_ok()))
}

/// Lets go of what the closed window held.
pub fn closed(app: &AppHandle) {
    let client = lock(&app.state::<Main>().client).take();
    drop(client);
    dock(app, false);
}

/// Puts the app in the macOS Dock, where it has no place without a window.
fn dock(_app: &AppHandle, _shown: bool) {
    #[cfg(target_os = "macos")]
    {
        use tauri::ActivationPolicy::{Accessory, Regular};
        // It fails only once the app ends.
        let _ = _app.set_activation_policy(if _shown { Regular } else { Accessory });
    }
}

/// Whether the page is loaded. It is not loaded again, since a reload drops
/// unsaved text.
pub static LOADED: AtomicBool = AtomicBool::new(false);

/// Whether the window may go to `url`: to its page once, and a frame of it to
/// any other. `tauri dev` reloads the page to show a change.
fn may_load(url: &Url) -> bool {
    let is_page = url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost");
    tauri::is_dev() || !is_page || !LOADED.swap(true, Ordering::Relaxed)
}

/// Builds the main window. What its page stores is the session's own: a folder
/// in the data folder, and on macOS, where WebKit picks the place, a profile
/// named for the data folder.
fn build<R: Runtime>(app: &AppHandle<R>, service: &Service) -> tauri::Result<WebviewWindow<R>> {
    let config = WindowConfig {
        label: MAIN.to_owned(),
        title: "Maleficium".to_owned(),
        width: 800.0,
        height: 600.0,
        maximized: true,
        browser_accelerator_keys: false,
        ..WindowConfig::default()
    };
    LOADED.store(false, Ordering::Relaxed);
    let (dirs, service) = (service.dirs(), service.clone());
    let window = WebviewWindowBuilder::from_config(app, &config)?
        .on_navigation(may_load)
        .on_new_window(move |url, _| open_outside(&service, &url));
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
fn open_outside<R: Runtime>(service: &Service, url: &Url) -> NewWindowResponse<R> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if matches!(url.scheme(), "http" | "https" | "mailto") {
        let mut last = lock(&LAST);
        if last.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            *last = Some(Instant::now());
            // A quote, which a mail address may hold, ends an argument on Windows.
            let url = url.as_str().replace('"', "%22");
            let service = service.clone();
            tauri::async_runtime::spawn_blocking(move || {
                if let Err(e) = mfw_project::proc::open_outside(&url) {
                    service.problem(None, format!("A link did not open: {e}"));
                }
            });
        }
    }
    NewWindowResponse::Deny
}

/// GTK's own calls, since tao does not focus a window that is still minimized.
/// Without a token a Wayland desktop may only say that the window is ready.
#[cfg(target_os = "linux")]
fn raise<R: Runtime>(window: WebviewWindow<R>, token: String) -> tauri::Result<()> {
    use gtk::prelude::{GtkWindowExt, WidgetExt};

    window.clone().run_on_main_thread(move || {
        let Ok(window) = window.gtk_window() else {
            return;
        };
        window.show_all();
        window.deiconify();
        if !token.is_empty() {
            window.set_startup_id(&token);
        }
        window.present();
    })
}

#[cfg(not(target_os = "linux"))]
fn raise<R: Runtime>(window: WebviewWindow<R>, _: String) -> tauri::Result<()> {
    window.show()?;
    window.unminimize()?;
    window.set_focus()
}
