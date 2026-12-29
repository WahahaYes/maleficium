//! The in-app article, served by URL rather than handed over as bytes.
//!
//! A frame's `srcdoc` (like `about:blank` and `blob:`) inherits its parent's
//! policy container, so the window's CSP (`script-src 'self'`) would govern
//! the article and every widget frame nested in it, and the reader's inline
//! script would never run. A document loaded from its own URL has only the
//! policy of its own bytes, the same as the exported bundle in a browser.
//!
//! [`article_open`] shelves the page of the last compile under a fresh token, and
//! [`protocol`] serves it at `/<token>`. The frame's sandbox gives it an
//! opaque origin (`ARTICLE_SANDBOX` in `src/lib/article.ts`).

use mfw_papers::bundle::ArticleAnchor;
use mfw_project::RootId;
use mfw_service::Attached;
use mfw_service::api::{ArticleBuildParams, Request as Op, Response as Answer};
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::Mutex;
use tauri::http::{Request, Response};
use tauri::{Manager, Runtime, State, UriSchemeContext};

use crate::window::Main;

/// The scheme the Article tab's frame loads from. The window CSP's
/// `frame-src` names it (`maleficium-article:`, and on Windows
/// `http://maleficium-article.localhost`), and `data:`, which is what the
/// download of a listing is.
pub const SCHEME: &str = "maleficium-article";

/// The latest page per project id: `(token, html)`.
#[derive(Default)]
pub struct Shelf(Mutex<HashMap<RootId, (String, String)>>);

/// 32 hex characters nobody can guess.
fn fresh_token() -> String {
    let keyed = RandomState::new();
    format!("{:016x}{:016x}", keyed.hash_one(0), keyed.hash_one(1))
}

impl Shelf {
    /// Shelves `html` in place of the project's last page; its token.
    fn put(&self, root_id: RootId, html: String) -> String {
        let token = fresh_token();
        let mut pages = mfw_project::lock(&self.0);
        pages.insert(root_id, (token.clone(), html));
        token
    }

    /// Drops every page, once no window shows one.
    pub fn clear(&self) {
        let mut pages = mfw_project::lock(&self.0);
        pages.clear();
    }

    fn get(&self, token: &str) -> Option<String> {
        let pages = mfw_project::lock(&self.0);
        let page = pages.values().find(|(t, _)| t == token);
        page.map(|(_, html)| html.clone())
    }
}

/// A shelved article: the token its page is served under, and the heading
/// anchors the editor-to-article sync scrolls to.
#[derive(serde::Serialize)]
pub struct Opened {
    token: String,
    anchors: Vec<ArticleAnchor>,
}

/// Shelve the page of a project's last compile for the frame, once it is made.
/// Only its token and anchors are returned.
#[tauri::command(async)]
pub async fn article_open(
    main: State<'_, Main>,
    shelf: State<'_, Shelf>,
    params: ArticleBuildParams,
) -> Result<Opened, String> {
    let root_id = params.root_id;
    let build = |client: Attached| client.call(Op::ArticleBuild(params));
    let Answer::ArticleBuild(page) = main.run(build).await? else {
        return Err("the article was not built".to_owned());
    };
    Ok(Opened {
        token: shelf.put(root_id, page.html),
        anchors: page.anchors,
    })
}

fn reply(status: u16, mime: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// `GET /<token>`: the shelved page, else 404.
pub fn protocol<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    req: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    if req.method() != "GET" {
        return reply(404, "text/plain", Vec::new());
    }
    let token = req.uri().path().trim_start_matches('/');
    match ctx.app_handle().state::<Shelf>().get(token) {
        Some(html) => reply(200, "text/html; charset=utf-8", html.into_bytes()),
        None => reply(404, "text/plain", b"no such article".to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_page_per_project_is_served_and_replaces_the_last() {
        let shelf = Shelf::default();
        let id = |digit: &str| digit.repeat(32).parse().unwrap();
        let put = |project: &str, html: &str| shelf.put(id(project), html.into());
        let (a1, b) = (put("a", "<p>a1</p>"), put("b", "<p>b</p>"));
        assert_eq!(shelf.get(&a1).as_deref(), Some("<p>a1</p>"));
        let a2 = put("a", "<p>a2</p>");
        assert_eq!(shelf.get(&a1), None, "a replaced page is gone");
        assert_eq!(shelf.get(&a2).as_deref(), Some("<p>a2</p>"));
        assert_eq!(shelf.get(&b).as_deref(), Some("<p>b</p>"));
        assert_eq!((shelf.get(""), shelf.get("nope")), (None, None));
    }

    #[test]
    fn tokens_are_hex_and_never_repeat_or_name_the_project() {
        let shelf = Shelf::default();
        let id = "a".repeat(32).parse().unwrap();
        let token = || shelf.put(id, String::new());
        let (one, two) = (token(), token());
        assert_eq!(one.len(), 32);
        assert!(one.chars().all(|c| c.is_ascii_hexdigit()), "{one}");
        assert_ne!(one, two);
    }
}
