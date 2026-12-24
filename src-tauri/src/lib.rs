use mfw_service::session::SessionMode;
use mfw_service::{ClientKind, Service, ServiceConfig};

mod article;
mod commands;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> tauri::Result<()> {
    // The window keeps Tauri's app dirs: its plugin-fs reads are scoped to
    // them.
    let service = Service::new(ServiceConfig {
        dirs: mfw_cli::dirs::app(),
        engine: mfw_project::engine::EngineCfg::from_env(),
        mode: SessionMode::Window,
    });
    tauri::Builder::default()
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(service.attach(ClientKind::Window))
        .manage(article::Shelf::default())
        .register_uri_scheme_protocol(article::SCHEME, article::protocol)
        .invoke_handler(tauri::generate_handler![
            commands::api::call,
            commands::api::blob,
            commands::api::subscribe,
            article::article_open
        ])
        .build(tauri::generate_context!())?
        .run(move |_, event| {
            if let tauri::RunEvent::Exit = event {
                service.shutdown();
            }
        });
    Ok(())
}
