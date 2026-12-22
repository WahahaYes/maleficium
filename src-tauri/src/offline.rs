//! What keeps the editor window's webview off the network, beside the page
//! policy of its Article tab: the tab runs a project's widgets without
//! asking, and a policy does not hold everything a widget can do.
//!
//! The dead proxy ([`dead_proxy`]): every request the webview makes goes to a
//! proxy that nothing serves. That stops what no policy covers: the violation
//! reports a widget asks for in a policy of its own, and the connection and
//! DNS lookup that a preconnect or a click on a link starts.
//!
//! WebRTC ([`no_webrtc`]) does not go through an HTTP proxy, so its
//! constructors are removed from every frame before any script of the frame
//! runs.
//!
//! What was seen: on Linux (WebKitGTK), nothing left the webview. macOS and
//! Windows get the same proxy and have not been run. Chromium uses no proxy
//! for localhost and link-local addresses, so on Windows a widget can still
//! open an empty connection there; the page's policy stops any request.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Config, Runtime, Url};

/// The discard port: a privileged one that nothing listens on.
const DEAD_PROXY: &str = "http://127.0.0.1:9";

/// Puts every window of `config` behind [`DEAD_PROXY`]. The app's own pages,
/// its IPC and the article page use addresses the app answers itself, which
/// no proxy sees. A dev build is left as it is, and so its Article tab is not
/// fully offline: it loads the app from `devUrl` through the same webview.
///
/// On Windows wry passes the proxy only while a window sets no
/// `additionalBrowserArgs`: setting them drops it without a word.
pub fn dead_proxy(config: &mut Config) -> tauri::Result<()> {
    if tauri::is_dev() {
        return Ok(());
    }
    let proxy = Url::parse(DEAD_PROXY).map_err(tauri::Error::InvalidUrl)?;
    for window in &mut config.app.windows {
        window.proxy_url = Some(proxy.clone());
    }
    Ok(())
}

/// The plugin that removes `RTCPeerConnection` from every frame of every
/// window, as each document starts.
pub fn no_webrtc<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("no-webrtc")
        .js_init_script_on_all_frames(
            "delete window.RTCPeerConnection; delete window.webkitRTCPeerConnection;",
        )
        .build()
}
