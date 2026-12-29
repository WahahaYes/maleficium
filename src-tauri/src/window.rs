//! The app's one window, which opens and closes while the app runs.

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use mfw_cli::life::{Life, Stay};
use mfw_project::dirs::path_hash;
use mfw_service::{Attached, ClientKind, Service};
use tauri::utils::config::WindowConfig;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Runtime, Url, WebviewWindow, WebviewWindowBuilder};

use crate::article::Shelf;
use crate::closing::{self, Next};

pub const MAIN: &str = "main";

/// What the main window is to the rest of the app.
pub struct Main {
    service: Service,
    life: Life,
    /// There from before the window opens until [`closed`].
    held: Mutex<Option<Held>>,
    /// Held to open or show the window, so that two launches do not both open
    /// one. The main thread never waits for it, since opening waits for the main
    /// thread.
    showing: Mutex<()>,
}

/// What goes with the window.
struct Held {
    /// The session's client, with the page's unsaved texts and projects.
    client: Attached,
    _stay: Stay,
}

impl Main {
    pub fn new(service: Service, life: Life) -> Self {
        Self {
            service,
            life,
            held: Mutex::default(),
            showing: Mutex::default(),
        }
    }

    fn held(&self) -> MutexGuard<'_, Option<Held>> {
        mfw_project::lock(&self.held)
    }

    fn showing(&self) -> MutexGuard<'_, ()> {
        mfw_project::lock(&self.showing)
    }

    /// The window as a client of the session.
    pub fn client(&self) -> Result<Attached, String> {
        let held = self.held();
        let held = held.as_ref().ok_or("the window is closed")?;
        Ok(held.client.clone())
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

/// Opens the window the app is started with, unless another launch did. An
/// error says why it cannot open, and the app then takes no window any more.
///
/// Not for the main thread, as [`show`].
pub fn start<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let main = app.state::<Main>();
    let _showing = main.showing();
    // Before a launch that waits for this one opens a window in an app that ends.
    open(app).inspect_err(|_| end(app))?;
    // Windows puts it behind the others when the app that Restart ended, and not
    // the user, started this one.
    #[cfg(windows)]
    if let Some(window) = app.get_webview_window(MAIN) {
        // The user can still click it.
        let _ = window.set_focus();
    }
    Ok(())
}

/// Opens the main window when there is none, and says whether there is one: not
/// once the app ends. An error says why it cannot open. For the one that holds
/// `showing`.
fn open<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let main = app.state::<Main>();
    if main.held().is_some() {
        return Ok(true);
    }
    let Some(stay) = main.life.stay() else {
        return Ok(false);
    };
    let client = main.service.attach(ClientKind::Window, "window");
    *main.held() = Some(Held {
        client,
        _stay: stay,
    });
    *crate::page() = None;
    #[cfg(target_os = "macos")]
    // It fails only once the app ends.
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    let built = build(app, &main.service);
    if built.is_err() {
        let held = main.held().take();
        drop(held);
        leave_dock(app);
    }
    built
        .map(|_| true)
        .map_err(|e| format!("cannot open the window: {e}"))
}

/// Has the app take no window from now on.
pub fn end<R: Runtime>(app: &AppHandle<R>) {
    app.state::<Main>().life.end();
}

/// Lets go of what the closed window held, and says what the app does now.
pub fn closed<R: Runtime>(app: &AppHandle<R>) -> Next {
    let main = app.state::<Main>();
    let next = closing::done();
    // A launch that finds no window must not open one in an app that ends.
    if next != Next::RunOn {
        end(app);
    }
    let held = main.held().take();
    drop(held);
    app.state::<Shelf>().clear();
    leave_dock(app);
    next
}

/// An app without a window has no place in the macOS Dock.
#[cfg(target_os = "macos")]
fn leave_dock<R: Runtime>(app: &AppHandle<R>) {
    // It fails only once the app ends.
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);
}

#[cfg(not(target_os = "macos"))]
fn leave_dock<R: Runtime>(_: &AppHandle<R>) {}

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
    let (dirs, service) = (service.dirs(), service.clone());
    let window = WebviewWindowBuilder::from_config(app, &config)?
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
        let mut last = mfw_project::lock(&LAST);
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

/// Brings the main window to the front, opening it when there is none, and says
/// whether it could. One that is about to close is not shown: the launch asks
/// again. `token` is its permission from the desktop to take the focus. An
/// error says why the window cannot open.
///
/// Not for the main thread, which opens the window meanwhile.
pub fn show<R: Runtime>(app: &AppHandle<R>, token: Option<String>) -> Result<bool, String> {
    let main = app.state::<Main>();
    let _showing = main.showing();
    if closing::is_near() || !open(app)? {
        return Ok(false);
    }
    let window = app.get_webview_window(MAIN);
    Ok(window.is_some_and(|window| raise(window, token).is_ok()))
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
