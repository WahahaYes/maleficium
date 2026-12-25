use mfw_cli::host::Host;
use mfw_service::{ClientKind, Service, ServiceConfig};
use std::io::{IsTerminal, Write};
use std::sync::{Mutex, MutexGuard, PoisonError};
use tauri::webview::PageLoadEvent;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

mod article;
mod closing;
mod commands;
#[cfg(target_os = "macos")]
mod menu;
mod window;

/// Runs the editor window on `config` until it closes. Agents share its
/// session through `host`, and another launch shows it. Without a host, or a
/// data folder it can use, it says why and opens nothing.
pub fn run(config: ServiceConfig, host: std::io::Result<Host>) -> anyhow::Result<()> {
    let dirs = config.dirs.clone();
    // A host without a data folder ends here: the dialog may stay up for long,
    // and the next launch gets the endpoint now.
    let host = host
        .map_err(|e| e.to_string())
        .and_then(|host| dirs.make_data().map(|()| host));
    let host = match host {
        Ok(host) => host,
        Err(why) if std::io::stderr().is_terminal() => anyhow::bail!(why),
        Err(why) => return refuse(why),
    };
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
    let app = builder.build(context())?;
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

fn context() -> tauri::Context {
    tauri::generate_context!()
}

/// Says on stderr and in a dialog why the window cannot open, and exits with 1
/// once the dialog is closed.
fn refuse(why: String) -> anyhow::Result<()> {
    // The dialog says it too.
    let _ = writeln!(std::io::stderr(), "Error: {why}");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let handle = app.handle().clone();
            app.dialog()
                .message(why)
                .title("Maleficium Cannot Start")
                .kind(MessageDialogKind::Error)
                .show(move |_| handle.exit(1));
            Ok(())
        })
        .build(context())?;
    app.run(|_, _| {});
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
