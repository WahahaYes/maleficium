//! The poster child's renderer: one hidden window per job, never shown,
//! never parented to the editor, destroyed (and on Linux its web process
//! killed) when the snapshot arrives or the job's hard time limit passes.
//!
//! The window loads a small host page from the `mfposter` scheme. The host
//! puts the runtime document (with its widget policy) into a sandboxed
//! `srcdoc` frame and speaks bridge protocol 1 to it unchanged: `ready`,
//! then `init` with the source bytes, then on `status loaded` a
//! `snapshot-request`; the `snapshot` reply goes back over the scheme. An
//! html folder need not speak the bridge: if it has not sent `ready` once
//! its frame has loaded, the host reports `unanswered` and the job ends at
//! once with no poster. The scheme answers only the window that owns a live
//! job, so nothing else can read a job's sources or post its result. The core decides everything
//! about the job (`maleficium_core::widgets::poster`); this module only runs
//! it. Speculative loading is off in the window before the host loads
//! (`crate::speculative`). On Linux and Windows each window keeps its
//! webview data in the folder the parent named (`--webview-dir`).

use maleficium_core::widgets::poster::{PosterBridge, PosterCause, PosterError, PosterJob};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use tauri::http::{Request, Response};
use tauri::{AppHandle, Manager, Runtime, UriSchemeContext, UriSchemeResponder};
use tauri::{WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// The scheme the host page, the runtime document and the sources come from.
pub const SCHEME: &str = "mfposter";
/// Window labels of renders start with this.
const LABEL_PREFIX: &str = "poster-";
/// The largest result body accepted (a data URL under 8 MiB, or a message).
const MAX_BODY: usize = 8 * 1024 * 1024;

/// The host page. `__W__` and `__H__` are the frame's CSS pixel size,
/// `__OPTIONAL__` whether the runtime may leave the bridge unanswered.
const HOST: &str = include_str!("poster/host.html");

struct Slot {
    job: Arc<PosterJob>,
    host: String,
    done: Sender<Result<String, PosterError>>,
    /// How far the bridge got, as the host page reports it.
    stage: Stage,
}

/// The last bridge step the host page saw from the runtime.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Opened,
    Ready,
    Loaded,
}

/// The error for a render that ran out of time, naming what the renderer
/// was still waiting for.
fn timeout_text(widget: &str, ms: u128, stage: Stage) -> String {
    let waited = match stage {
        Stage::Opened => "the runtime never sent `ready`",
        Stage::Ready => {
            "the runtime sent `ready` and got `init`, but never sent `status` with state `loaded` or `error`"
        }
        Stage::Loaded => {
            "the runtime reported `status` `loaded`, but never answered `snapshot-request` with a `snapshot` message carrying a PNG data URL in `png`"
        }
    };
    format!(
        "widget {widget}: no poster within {ms} ms: {waited} (docs/RUNTIMES.md, Bridge messages); its renderer was killed"
    )
}

/// Live renders by window label, and the webview data folder.
pub struct Renders {
    slots: Mutex<HashMap<String, Slot>>,
    #[cfg_attr(
        target_os = "macos",
        expect(dead_code, reason = "macOS webviews take no data folder")
    )]
    webview_dir: PathBuf,
}

impl Renders {
    pub fn new(webview_dir: PathBuf) -> Self {
        Self {
            slots: Mutex::default(),
            webview_dir,
        }
    }
}

static NEXT: AtomicU64 = AtomicU64::new(1);

fn host_url() -> tauri::Url {
    // Windows and Android serve custom schemes as http://<scheme>.localhost.
    #[cfg(windows)]
    let s = format!("http://{SCHEME}.localhost/host");
    #[cfg(not(windows))]
    let s = format!("{SCHEME}://localhost/host");
    // necro-allow rust/no-expect: built from a constant scheme, always parses
    tauri::Url::parse(&s).expect("a static url parses")
}

fn reply(status: u16, mime: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Cache-Control", "no-store")
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// The `mfposter` scheme: serves a live job to the window that owns it.
pub fn protocol<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    req: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let label = ctx.webview_label().to_string();
    let renders = ctx.app_handle().state::<Renders>();
    let mut slots = renders.slots.lock().unwrap_or_else(|e| e.into_inner());
    let Some(slot) = slots.get_mut(&label) else {
        return responder.respond(reply(404, "text/plain", b"no such render".to_vec()));
    };
    let path = req.uri().path();
    let post = req.method() == "POST";
    let res = match (post, path) {
        (false, "/host") => reply(200, "text/html", slot.host.clone().into_bytes()),
        (false, "/runtime") => reply(200, "text/plain", slot.job.document.clone().into_bytes()),
        (false, "/init") => reply(
            200,
            "application/json",
            serde_json::to_vec(&slot.job.init).unwrap_or_default(),
        ),
        (false, p) if p.starts_with("/source/") => {
            let key = &p["/source/".len()..];
            match slot.job.sources.iter().find(|(k, _)| k == key) {
                Some((_, bytes)) => reply(200, "application/octet-stream", bytes.clone()),
                None => reply(404, "text/plain", Vec::new()),
            }
        }
        (true, "/stage") => {
            match req.body().as_slice() {
                b"ready" => slot.stage = Stage::Ready,
                b"loaded" => slot.stage = Stage::Loaded,
                _ => {}
            }
            reply(204, "text/plain", Vec::new())
        }
        (true, "/unanswered") if slot.job.bridge == PosterBridge::Optional => {
            // necro-allow rust/swallowed-error: the receiver goes away once render timed out and returned; a late answer then has no one to hear it
            let _ = slot.done.send(Err(PosterError::new(
                PosterCause::NoBridge,
                format!(
                    "widget {}: {} does not answer the bridge (docs/RUNTIMES.md, Bridge messages); give it poster=, or answer the bridge, for a rendered poster",
                    slot.job.widget, slot.job.init.runtime
                ),
            )));
            reply(204, "text/plain", Vec::new())
        }
        (true, "/done" | "/fail") if req.body().len() <= MAX_BODY => {
            let text = String::from_utf8_lossy(req.body()).into_owned();
            // necro-allow rust/swallowed-error: the receiver goes away once render timed out and returned; a late answer then has no one to hear it
            let _ = slot.done.send(if path == "/done" {
                Ok(text)
            } else {
                Err(PosterError::new(
                    PosterCause::Crashed,
                    format!("widget {}: {text}", slot.job.widget),
                ))
            });
            reply(204, "text/plain", Vec::new())
        }
        _ => reply(404, "text/plain", Vec::new()),
    };
    drop(slots);
    responder.respond(res);
}

/// Kills the window's web process where the platform lets us (a runtime
/// spinning on its main thread would otherwise outlive the window), then
/// destroys the window.
fn kill<R: Runtime>(win: &WebviewWindow<R>) {
    #[cfg(target_os = "linux")]
    // necro-allow rust/swallowed-error: fails only once the webview or event loop is gone, which leaves no web process to end
    let _ = win.with_webview(|w| {
        use webkit2gtk::WebViewExt;
        w.inner().terminate_web_process();
    });
    // necro-allow rust/swallowed-error: fails only when the window is already gone, which is what this asks for
    let _ = win.destroy();
}

/// A seek job's view decodes and draws video without hardware
/// acceleration. On Linux WebKitGTK's default GL video sink reads every
/// common codec back as a transparent frame; with the policy off it hands
/// the exact frame. Per view, queued before the host page loads: the
/// editor and the other renders keep acceleration. Logs
/// `hardware acceleration off in <label>` to stderr.
fn software_video<R: Runtime>(win: &WebviewWindow<R>) {
    #[cfg(target_os = "linux")]
    {
        let label = win.label().to_string();
        let queued = win.with_webview(move |w| {
            use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};
            if let Some(s) = WebViewExt::settings(&w.inner()) {
                s.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
                eprintln!("hardware acceleration off in {label}");
            }
        });
        if let Err(e) = queued {
            eprintln!("hardware acceleration left on in {}: {e}", win.label());
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = win;
}

/// Runs one job in a fresh hidden window and returns the runtime's PNG data
/// URL. Blocks the calling thread (never the main thread) until the
/// snapshot arrives, the runtime reports an error, or the time limit
/// passes; the window is gone in every case.
pub fn render<R: Runtime>(app: &AppHandle<R>, job: Arc<PosterJob>) -> Result<String, PosterError> {
    let label = format!("{LABEL_PREFIX}{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let (tx, rx) = mpsc::channel();
    let (w, h) = job.size;
    let host = HOST
        .replace("__W__", &w.to_string())
        .replace("__H__", &h.to_string())
        .replace(
            "__OPTIONAL__",
            if job.bridge == PosterBridge::Optional {
                "true"
            } else {
                "false"
            },
        );
    let timeout = std::time::Duration::from_millis(job.timeout_ms);
    let seek = job.moment.is_some();
    let widget = job.widget.clone();
    let renders = app.state::<Renders>();
    renders
        .slots
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            label.clone(),
            Slot {
                job,
                host,
                done: tx,
                stage: Stage::Opened,
            },
        );
    // The window opens blank; speculative loading goes off before the host
    // page (and the widget in it) is navigated to, in the same queue.
    // necro-allow rust/no-expect: a constant url always parses
    let blank = tauri::Url::parse("about:blank").expect("a static url parses");
    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(blank))
        .title("Maleficium poster")
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .decorations(false)
        .resizable(false)
        .inner_size(f64::from(w), f64::from(h));
    #[cfg(any(target_os = "linux", windows))]
    let builder = builder.data_directory(renders.webview_dir.clone());
    let built = builder.build();
    let out = match built {
        Err(e) => Err(PosterError::new(
            PosterCause::Crashed,
            format!("widget {widget}: cannot open the poster renderer: {e}"),
        )),
        Ok(win) => {
            crate::speculative::off(&win);
            if seek {
                software_video(&win);
            }
            let r = match win.navigate(host_url()) {
                Err(e) => Err(PosterError::new(
                    PosterCause::Crashed,
                    format!("widget {widget}: cannot load the poster host: {e}"),
                )),
                Ok(()) => match rx.recv_timeout(timeout) {
                    // The snapshot, or why there is none.
                    Ok(r) => r,
                    Err(_) => {
                        let stage = renders
                            .slots
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&label)
                            .map_or(Stage::Opened, |s| s.stage);
                        Err(PosterError::new(
                            PosterCause::Timeout,
                            timeout_text(&widget, timeout.as_millis(), stage),
                        ))
                    }
                },
            };
            kill(&win);
            r
        }
    };
    renders
        .slots
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&label);
    out
}

#[cfg(test)]
mod tests {
    use super::{Stage, timeout_text};

    #[test]
    fn a_timeout_names_the_bridge_step_it_waited_for() {
        let at = |stage| timeout_text("fig", 20000, stage);
        assert!(at(Stage::Opened).contains("never sent `ready`"));
        assert!(at(Stage::Ready).contains("never sent `status`"));
        let loaded = at(Stage::Loaded);
        assert!(loaded.contains("never answered `snapshot-request`"));
        assert!(loaded.starts_with("widget fig: no poster within 20000 ms"));
        assert!(loaded.contains("Bridge messages"));
    }
}
