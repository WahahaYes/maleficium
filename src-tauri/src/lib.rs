use mfw_service::log::{self, LogSink};
use mfw_service::session::SessionMode;
use mfw_service::{ClientKind, Service, ServiceConfig};
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::webview::PageLoadEvent;

mod article;
mod commands;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> tauri::Result<()> {
    // The window keeps Tauri's app dirs: its plugin-fs reads are scoped to
    // them.
    let dirs = mfw_cli::dirs::app();
    let path = log::file(&dirs);
    log::install_panic_hook(path.clone());
    let service = Service::new(ServiceConfig {
        dirs,
        engine: mfw_project::engine::EngineCfg::from_env(),
        mode: SessionMode::Window,
        hosted: false,
        log: LogSink::File { path },
    });
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(no_reload())
        .manage(service.attach(ClientKind::Window, "window"))
        .manage(article::Shelf::default())
        .register_uri_scheme_protocol(article::SCHEME, article::protocol)
        .invoke_handler(tauri::generate_handler![
            commands::api::call,
            commands::api::blob,
            commands::api::subscribe,
            article::article_open
        ]);
    // macOS may end the page's process, and the app loads the page again.
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| {
        *page() = None;
        if let Err(e) = webview.reload() {
            eprintln!("cannot load the page again: {e}");
        }
    });
    builder
        .build(tauri::generate_context!())?
        .run(move |_, event| {
            if let tauri::RunEvent::Exit = event {
                service.shutdown();
            }
        });
    Ok(())
}

/// The window's page, once it has loaded.
static PAGE: Mutex<Option<tauri::Url>> = Mutex::new(None);

fn page() -> MutexGuard<'static, Option<tauri::Url>> {
    PAGE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Refuses to load the window's page a second time, since a reload drops
/// unsaved text. `tauri dev` reloads it to show a change.
fn no_reload<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("no-reload")
        .on_page_load(|_, load| {
            if load.event() == PageLoadEvent::Finished {
                page().get_or_insert_with(|| load.url().clone());
            }
        })
        .on_navigation(|_, url| tauri::is_dev() || page().as_ref() != Some(url))
        .build()
}
