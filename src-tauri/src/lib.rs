use tauri::Manager;

mod article;
mod commands;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        // The window keeps Tauri's app dirs: its plugin-fs reads are scoped
        // to them.
        .manage(mfw_service::Service::new(mfw_service::ServiceConfig {
            dirs: mfw_cli::dirs::app(),
            engine: mfw_project::engine::EngineCfg::from_env(),
            mode: mfw_service::session::SessionMode::Window,
        }))
        .manage(article::Shelf::default())
        .register_uri_scheme_protocol(article::SCHEME, article::protocol)
        .invoke_handler(tauri::generate_handler![
            commands::api::core_request,
            commands::api::blob,
            commands::api::subscribe,
            article::article_open
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event
                && let Some(cx) = app.try_state::<mfw_service::Service>()
            {
                mfw_service::compile::shutdown(&cx);
            }
        });
    Ok(())
}
