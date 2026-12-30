#[cfg(target_os = "linux")]
use anyhow::Context;
use closing::Next;
use mfw_cli::host::{Host, Hosting};
use mfw_cli::life::{Life, WAIT};
use mfw_project::lock;
use mfw_service::{Service, ServiceConfig};
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, RunEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

mod article;
mod closing;
mod commands;
#[cfg(target_os = "macos")]
mod menu;
mod window;

/// Runs the app on `config`, at first with its window or without one, until it
/// quits or nobody uses it. Agents share its session through `host`, and
/// another launch shows the window. `args` start the app again on the same
/// folders and engine. Without a host, a data folder it can use, or the window
/// it is started with, it says why and does not run.
pub fn run(
    config: ServiceConfig,
    host: std::io::Result<Host>,
    window: bool,
    args: Vec<OsString>,
) -> anyhow::Result<()> {
    // A host without a data folder ends here: the dialog may stay up for long,
    // and the next launch gets the endpoint now.
    let host = host
        .map_err(|e| e.to_string())
        .and_then(|host| config.dirs.make_data().map(|()| host));
    let host = match host {
        Ok(host) => host,
        // A dialog would come up on a desktop where nobody asked for the app.
        Err(why) if !window || std::io::stderr().is_terminal() => anyhow::bail!(why),
        Err(why) => {
            let app = tauri::Builder::default()
                .plugin(tauri_plugin_dialog::init())
                .setup(move |app| {
                    refuse(app.handle(), why);
                    Ok(())
                })
                .build(context())?;
            app.run(|_, _| {});
            return Ok(());
        }
    };
    // GTK says why it cannot start, where the event loop would panic.
    #[cfg(target_os = "linux")]
    gtk::init().context("there is no display to open the app on")?;
    let service = Service::new(config);
    let life = Life::new(WAIT);
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(no_reload())
        .manage(window::Main::new(service.clone(), life.clone()))
        .manage(article::Shelf::default())
        .register_uri_scheme_protocol(article::SCHEME, article::protocol)
        .invoke_handler(tauri::generate_handler![
            commands::api::call,
            commands::api::blob,
            commands::api::subscribe,
            article::article_open,
            closing::close_heard,
            closing::close_kept,
            closing::quit,
            closing::restart
        ])
        .on_window_event(closing::on_window_event);
    #[cfg(target_os = "macos")]
    let builder = menu::with_quit(builder);
    // An app without a window leaves the focus where it is.
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(window);
    // macOS may end the page's process, and the app loads the page again.
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| {
        *page() = None;
        // It fails only once the app ends.
        let _ = webview.reload();
    });
    let app = builder.build(context())?;
    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app;
        if !window {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        }
        app
    };
    let mut host = Some(host);
    let hosting = Arc::new(Mutex::new(None));
    let mut restarts = false;
    app.run(move |app, event| match event {
        RunEvent::Ready => {
            let Some(host) = host.take() else { return };
            let (shows, exits) = (app.clone(), app.clone());
            *lock(&hosting) = Some(host.serve(
                service.clone(),
                life.clone(),
                move |asked| window::show(&shows, asked.token),
                move || exits.exit(0),
            ));
            if window {
                let (app, hosting) = (app.clone(), hosting.clone());
                std::thread::spawn(move || {
                    if let Err(why) = window::start(&app) {
                        // The dialog may stay up for long, and the next launch
                        // gets the endpoint now.
                        quit(&hosting);
                        refuse(&app, why);
                    }
                });
            }
        }
        // The Dock and Finder focus the app, but leave a minimized window so.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => {
            let (app, service) = (app.clone(), service.clone());
            std::thread::spawn(move || {
                if let Err(e) = window::show(&app, None) {
                    service.problem(None, e);
                }
            });
        }
        // The window is gone. An exit that was asked for has a code.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => match window::closed(app) {
            Next::RunOn => api.prevent_exit(),
            Next::Quit => {}
            Next::Restart => restarts = true,
        },
        RunEvent::Exit => {
            quit(&hosting);
            if restarts {
                restart(app, &args);
            }
        }
        _ => {}
    });
    Ok(())
}

/// Ends the session, or waits until the one who ends it already is done.
fn quit(hosting: &Mutex<Option<Hosting>>) {
    let mut hosting = lock(hosting);
    if let Some(hosting) = hosting.take() {
        hosting.quit();
    }
}

/// Starts the app that is installed now with `args`.
fn restart(app: &AppHandle, args: &[OsString]) -> ! {
    app.cleanup_before_exit();
    let mut env = app.env();
    env.args_os.truncate(1);
    env.args_os.extend_from_slice(args);
    // Without the paths of the AppImage's mount, which the new app would pass on.
    #[cfg(target_os = "linux")]
    if let Ok(exe) = tauri::process::current_binary(&env) {
        let mut next = mfw_project::proc::ChildSpec::new(exe, ".");
        next.args = args.to_vec();
        if mfw_project::proc::spawn_detached(&next).is_ok() {
            std::process::exit(0);
        }
    }
    tauri::process::restart(&env)
}

fn context() -> tauri::Context {
    tauri::generate_context!()
}

/// Says on stderr and in a dialog why the window cannot open, and exits with 1
/// once the dialog is closed.
fn refuse(app: &AppHandle, why: String) {
    // The dialog says it too.
    let _ = writeln!(std::io::stderr(), "Error: {why}");
    let handle = app.clone();
    app.dialog()
        .message(why)
        .title("Maleficium Cannot Start")
        .kind(MessageDialogKind::Error)
        .show(move |_| handle.exit(1));
}

/// The page of the window that is open, once it has loaded.
static PAGE: Mutex<Option<tauri::Url>> = Mutex::new(None);

fn page() -> MutexGuard<'static, Option<tauri::Url>> {
    lock(&PAGE)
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
