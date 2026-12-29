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
use mfw_service::api::{ArticleBuildParams, Request as Op, Response as Answer};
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

/// Has the frame's scheme serve the page of a project's last compile, once it is
/// made. Returns the token of its folder, the same one each time.
#[tauri::command(async)]
pub async fn article_open(
    main: State<'_, Main>,
    shelf: State<'_, Shelf>,
    params: ArticleBuildParams,
) -> Result<String, String> {
    let build = |client: Attached| client.call(Op::ArticleBuild(params));
    let Answer::ArticleBuild(page) = main.run(build).await? else {
        return Err("the article was not built".to_owned());
    };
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
