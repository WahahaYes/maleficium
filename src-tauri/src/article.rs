//! The in-app article, served by URL rather than handed over as bytes.
//!
//! A frame's `srcdoc` (like `about:blank` and `blob:`) inherits its parent's
//! policy container, so the window's CSP (`script-src 'self'`) would govern
//! the article and every widget frame nested in it, and the reader's inline
//! script would never run. A document loaded from its own URL has only the
//! policy of its own bytes, the same as the exported bundle in a browser.
//!
//! [`article_open`] gives the folder of a project's page a token, and
//! [`protocol`] serves the files in it at `/<token>/`. The frame's sandbox gives
//! it an opaque origin (`ARTICLE_SANDBOX` in `src/lib/article.ts`).

use mfw_papers::bundle;
use mfw_service::Attached;
use mfw_service::api::{ExportPreviewParams, JobPollParams, Request as Op, Response as Answer};
use mfw_service::compile::{JobOutcome, JobState};
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::http::{Request, Response};
use tauri::{Manager, Runtime, State, UriSchemeContext};

use crate::window::Main;

/// The scheme the Article tab's frame loads from. The window CSP's
/// `frame-src` names it (`maleficium-article:`, and on Windows
/// `http://maleficium-article.localhost`), and `data:`, which is what the
/// download of a listing is.
pub const SCHEME: &str = "maleficium-article";

/// The folders served, by token: a hash of the folder nobody can guess, as it is
/// keyed at random.
#[derive(Default)]
pub struct Shelf(Mutex<HashMap<String, PathBuf>>);

/// Where the page is, once the export `params` asks for has ended.
fn made(client: &Attached, params: ExportPreviewParams) -> Result<String, String> {
    let Answer::ExportPreview(started) = client.call(Op::ExportPreview(params))? else {
        return Err("no page was asked for".to_owned());
    };
    loop {
        let poll = Op::JobPoll(JobPollParams {
            job: started.job.clone(),
            wait_ms: Some(60_000),
            tail: None,
        });
        if let Answer::JobPoll(polled) = client.call(poll)?
            && let JobState::Ended { outcome } = polled.job.state
            && let JobOutcome::Export(ended) = outcome
        {
            return Ok(ended.exported.ok_or(ended.message)?.path);
        }
    }
}

/// Has the frame's scheme serve the page of a project's last compile, once it is
/// made. Returns the token of its folder, the same one each time.
#[tauri::command(async)]
pub async fn article_open(
    main: State<'_, Main>,
    shelf: State<'_, Shelf>,
    params: ExportPreviewParams,
) -> Result<String, String> {
    let page = main.run(|client| made(&client, params)).await?;
    let folder = Path::new(&page).parent().ok_or("the page has no folder")?;
    let mut folders = mfw_project::lock(&shelf.0);
    let token = format!("{:016x}", folders.hasher().hash_one(folder));
    folders.insert(token.clone(), folder.to_owned());
    Ok(token)
}

/// `GET /<token>/<address>`: a file of the folder, else 404.
pub fn protocol<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    req: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let path = req.uri().path().trim_start_matches('/');
    let file = path.split_once('/').and_then(|(token, address)| {
        let folder = mfw_project::lock(&ctx.app_handle().state::<Shelf>().0)
            .get(token)
            .cloned()?;
        bundle::file_of(&folder, address)
    });
    let (status, (mime, body)) = match file {
        Some(file) => (200, file),
        None => (404, ("text/plain", Vec::new())),
    };
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .unwrap_or_default()
}
