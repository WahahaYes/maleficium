use std::sync::Arc;
use tauri::Manager;

mod article;
mod commands;
mod poster;
mod speculative;

/// The app's one context: assets and config are embedded once.
fn context() -> tauri::Context {
    tauri::generate_context!()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        // The window keeps Tauri's app dirs: its plugin-fs reads are scoped
        // to them. Posters render in this binary's `--render-posters` child.
        .manage(maleficium_core::Core::new(maleficium_core::CoreConfig {
            dirs: maleficium_core::app_dirs(),
            engine: maleficium_core::EngineCfg::from_env(),
            poster_exe: std::env::current_exe().ok(),
        }))
        .register_uri_scheme_protocol(article::SCHEME, article::protocol)
        .setup(|app| {
            // The editor window from the config: it loads no widget or
            // author content before setup, so the flags are set first.
            for win in app.webview_windows().values() {
                speculative::off(win);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::api::core_request,
            commands::api::blob,
            commands::compile::compile_tex,
            commands::compile::cancel_compile,
            commands::preview::preview_in_browser,
            commands::widget_approval::auto_approve,
            commands::widget_approval::runtime_decide,
            commands::widget_approval::runtime_forget,
            commands::widget_approval::runtime_review
        ])
        .build(context())?
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(cx) = app.try_state::<maleficium_core::Core>()
            {
                maleficium_core::compile::shutdown(&cx);
                maleficium_core::reflow::convert::shutdown(&cx);
            }
        });
    Ok(())
}

/// `maleficium --render-posters --webview-dir <dir>`: the poster child.
/// Reads one JSON `PosterJob` per stdin line, renders it in a hidden window
/// whose webview keeps its data in `webview_dir`, and writes one
/// `PosterReply` per stdout line, in order; exits once stdin closes. With no
/// display it renders nothing and answers every job with why.
pub fn render_posters(webview_dir: std::path::PathBuf) -> anyhow::Result<()> {
    use maleficium_core::widgets::poster::cache::{NO_DISPLAY, display_available};
    use maleficium_core::widgets::poster::{PosterCause, PosterError, PosterJob, PosterReply};
    use std::io::BufRead;
    if !display_available() {
        for line in std::io::stdin().lock().lines() {
            let line = line?;
            if !line.trim().is_empty() {
                let widget = serde_json::from_str::<PosterJob>(&line).map(|j| j.widget);
                answer(&PosterReply::of(
                    &widget.unwrap_or_default(),
                    Err(PosterError::new(
                        PosterCause::NoDisplay,
                        NO_DISPLAY.to_string(),
                    )),
                ));
            }
        }
        return Ok(());
    }
    let mut ctx = context();
    // No editor window: every window here is a poster render.
    ctx.config_mut().app.windows.clear();
    let app = tauri::Builder::default()
        .manage(poster::Renders::new(webview_dir))
        .register_asynchronous_uri_scheme_protocol(poster::SCHEME, poster::protocol)
        .setup(move |app| {
            // No Dock icon per compile.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                for line in std::io::stdin().lock().lines() {
                    let Ok(line) = line else { break };
                    if line.trim().is_empty() {
                        continue;
                    }
                    answer(&match serde_json::from_str::<PosterJob>(&line) {
                        Ok(job) => {
                            let widget = job.widget.clone();
                            PosterReply::of(&widget, poster::render(&handle, Arc::new(job)))
                        }
                        Err(e) => PosterReply::of(
                            "",
                            Err(PosterError::new(
                                PosterCause::Crashed,
                                format!("bad job line: {e}"),
                            )),
                        ),
                    });
                }
                handle.exit(0);
            });
            Ok(())
        })
        .build(ctx)?;
    // run_return, not run: run never returns (it exits the process itself).
    app.run_return(|_, event| {
        // A destroyed render window is often the last one; only the end of
        // input (an explicit exit) ends the run.
        if let tauri::RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            api.prevent_exit();
        }
    });
    Ok(())
}

/// Writes one reply line to stdout, the parent's pipe.
fn answer(reply: &maleficium_core::widgets::poster::PosterReply) {
    use std::io::Write;
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{}", serde_json::to_string(reply).unwrap_or_default());
    // necro-allow rust/swallowed-error: stdout is the parent's pipe; a failed flush means the parent stopped reading and no longer waits for this answer
    let _ = o.flush();
}
