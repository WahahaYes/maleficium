use tauri::Manager;

mod article;
mod commands;
mod speculative;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        // A plugin's init script reaches a window from the config only when
        // the plugin is registered here, before the window exists.
        .plugin(speculative::no_webrtc())
        // The window keeps Tauri's app dirs: its plugin-fs reads are scoped
        // to them.
        .manage(maleficium_core::Core::new(maleficium_core::CoreConfig {
            dirs: maleficium_core::app_dirs(),
            engine: maleficium_core::EngineCfg::from_env(),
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
            commands::api::subscribe,
            commands::widget_approval::auto_approve,
            commands::widget_approval::runtime_decide,
            commands::widget_approval::runtime_forget,
            commands::widget_approval::runtime_review
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(cx) = app.try_state::<maleficium_core::Core>()
            {
                maleficium_core::compile::shutdown(&cx);
            }
        });
    Ok(())
}
