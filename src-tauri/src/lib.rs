use mfw_cli::host::Host;
use mfw_service::{ClientKind, Service, ServiceConfig};
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::webview::PageLoadEvent;

mod article;
mod closing;
mod commands;
#[cfg(target_os = "macos")]
mod menu;
mod window;

/// Runs the editor window on `config` until it closes. Agents share its
/// session through `host`, and another launch shows it.
pub fn run(config: ServiceConfig, host: Host) -> anyhow::Result<()> {
    let dirs = config.dirs.clone();
    let service = Service::new(config);
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(no_reload())
        .manage(service.attach(ClientKind::Window, "window"))
        .manage(article::Shelf::default())
        .register_uri_scheme_protocol(article::SCHEME, article::protocol)
        .invoke_handler(tauri::generate_handler![
            commands::api::call,
            commands::api::blob,
            commands::api::subscribe,
            article::article_open,
            closing::close_heard,
            closing::restart
        ])
        .on_window_event(closing::on_window_event)
        .setup(move |app| {
            window::open_main(app.handle(), &dirs)?;
            Ok(())
        });
    #[cfg(target_os = "macos")]
    let builder = menu::with_quit(builder);
    // macOS may end the page's process, and the app loads the page again.
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| {
        *page() = None;
        if let Err(e) = webview.reload() {
            eprintln!("cannot load the page again: {e}");
        }
    });
    let app = builder.build(tauri::generate_context!())?;
    let handle = app.handle().clone();
    let hosting = host.serve(service, move |asked| {
        window::show_main(&handle, asked.token)
    });
    let mut hosting = Some(hosting);
    app.run(move |_app, event| {
        // The Dock and Finder focus the app, but leave a minimized window so.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } = event
        {
            window::show_main(_app, None);
        }
        // The window closed, Quit, or a restart that was requested.
        if let tauri::RunEvent::Exit = event
            && let Some(hosting) = hosting.take()
        {
            hosting.quit();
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
