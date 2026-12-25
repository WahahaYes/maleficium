//! The macOS menu bar: Tauri's default one, with a Quit that closes the window.

use tauri::menu::{Menu, MenuItem};
use tauri::{Builder, Manager, Runtime};

const QUIT: &str = "quit";

/// Gives the app its menu. The predefined Quit ends the app without asking the
/// window to close, which is when the page saves unsaved text.
pub fn with_quit<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .menu(|app| {
            let menu = Menu::default(app)?;
            // Quit is the last item of the first menu, the app's own.
            let items = menu.items()?;
            if let Some(own) = items.first().and_then(|item| item.as_submenu())
                && let Some(quit) = own.items()?.last()
                && let Some(predefined) = quit.as_predefined_menuitem()
            {
                let text = predefined.text()?;
                own.remove(predefined)?;
                own.append(&MenuItem::with_id(app, QUIT, text, true, Some("Cmd+Q"))?)?;
            }
            Ok(menu)
        })
        .on_menu_event(|app, event| {
            if event.id() == QUIT
                && let Some(window) = app.get_webview_window(crate::window::MAIN)
                && let Err(e) = window.close()
            {
                eprintln!("cannot close the window: {e}");
            }
        })
}
