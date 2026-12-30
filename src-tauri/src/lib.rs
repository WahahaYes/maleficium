use std::ffi::OsString;
use std::io::IsTerminal;
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
use anyhow::Context;
use closing::Next;
use mfw_cli::host::Host;
use mfw_project::{lock, proc};
use mfw_service::{Service, ServiceConfig};
use tauri::RunEvent;

mod article;
mod closing;
mod commands;
#[cfg(target_os = "macos")]
mod menu;
mod window;

/// Runs the app on `config`, at first with its window or without one, until it
/// quits or nobody uses it. `args` start the app again on the same folders and
/// engine. Without a host, or the window it is started with, it says why.
pub fn run(
    config: ServiceConfig,
    host: std::io::Result<Host>,
    window: bool,
    args: Vec<OsString>,
) -> anyhow::Result<()> {
    let ran = host
        .map_err(Into::into)
        .and_then(|host| run_as(config, host, window, args));
    // Nobody may see the stderr of an app that the desktop started.
    if let Err(why) = &ran
        && window
        && !std::io::stderr().is_terminal()
    {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Maleficium Cannot Start")
            .set_description(format!("{why:#}"))
            .show();
    }
    ran
}

fn run_as(
    config: ServiceConfig,
    mut host: Host,
    window: bool,
    args: Vec<OsString>,
) -> anyhow::Result<()> {
    // GTK says why it cannot start, where the event loop would panic.
    #[cfg(target_os = "linux")]
    gtk::init().context("there is no display to open the app on")?;
    // Asked before an update can replace it.
    let exe = proc::own_program()?;
    let service = Service::new(config);
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(window::Main::new(service.clone()))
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
    let builder = menu::with_quit(builder)
        // An app without a window leaves the focus where it is.
        .activate_ignoring_other_apps(window)
        // macOS may end the page's process, and the app loads the page again.
        .on_web_content_process_terminate(|webview| {
            window::LOADED.store(false, std::sync::atomic::Ordering::Relaxed);
            // It fails only once the app ends.
            let _ = webview.reload();
        });
    let app = builder.build(tauri::generate_context!())?;
    #[cfg(target_os = "macos")]
    let app = {
        let mut app = app;
        if !window {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
        }
        app
    };
    let (shows, exits) = (app.handle().clone(), app.handle().clone());
    host.serve(
        service.clone(),
        move |token| window::show(&shows, token),
        move || exits.exit(0),
    );
    let failed = Arc::new(Mutex::new(None));
    if window {
        let (app, failed) = (app.handle().clone(), failed.clone());
        std::thread::spawn(move || {
            if let Err(why) = window::show(&app, String::new()) {
                *lock(&failed) = Some(why);
                app.exit(1);
            }
        });
    }
    let restarts = Arc::new(Mutex::new(false));
    let restart = restarts.clone();
    let mut host = Some(host);
    app.run_return(move |app, event| match event {
        // The Dock and Finder focus the app, but leave a minimized window so.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => {
            let (app, service) = (app.clone(), service.clone());
            std::thread::spawn(move || {
                if let Err(e) = window::show(&app, String::new()) {
                    service.problem(None, e);
                }
            });
        }
        // The window is gone. An exit that was asked for has a code.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => {
            window::closed(app);
            let next = closing::done();
            *lock(&restart) = next == Next::Restart;
            if next == Next::RunOn {
                api.prevent_exit();
            }
        }
        // Nothing after the loop runs when the system ends the app.
        RunEvent::Exit => {
            if let Some(host) = host.take() {
                host.quit(&service);
            }
        }
        _ => {}
    });
    if let Some(why) = lock(&failed).take() {
        anyhow::bail!(why);
    }
    if *lock(&restarts) {
        let mut next = proc::ChildSpec::new(&exe, exe.parent().unwrap_or(&exe));
        next.args = args;
        proc::spawn_detached(&next).map_err(anyhow::Error::msg)?;
    }
    Ok(())
}
