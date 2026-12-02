//! The MCP App Views: their `ui://` resources, `_meta.ui` for tools, and the
//! `resources/read` answer.

/// deletes `/v1` in the same change.
pub(crate) const SNIPPET_VIEW_URI: &str = "ui://maleficium/snippet/v1";
pub(crate) const SNIPPET_VIEW_HTML: &str = include_str!("../views/snippet.html");
/// The compile dashboard View: a `paper` start job's status, phase, log
/// tail, findings and a cancel button, polled through `paper` poll.
pub(crate) const COMPILE_VIEW_URI: &str = "ui://maleficium/compile/v1";
pub(crate) const COMPILE_VIEW_HTML: &str = include_str!("../views/compile.html");
/// Every View, by the URI its tools name.
pub(crate) const VIEWS: &[(&str, &str)] = &[
    (SNIPPET_VIEW_URI, SNIPPET_VIEW_HTML),
    (COMPILE_VIEW_URI, COMPILE_VIEW_HTML),
];
/// The MCP Apps extension id and the MIME type its Views are served as.
pub(crate) const UI_EXTENSION: &str = "io.modelcontextprotocol/ui";
pub(crate) const UI_MIME: &str = "text/html;profile=mcp-app";

/// `_meta.ui` for a tool: the View it renders in, and who may call it
/// (`["app"]` hides a tool from the model).
pub(crate) fn ui_meta(resource_uri: Option<&str>, visibility: &[&str]) -> rmcp::model::MetaObject {
    let mut ui = serde_json::Map::new();
    if let Some(uri) = resource_uri {
        ui.insert("resourceUri".into(), uri.into());
    }
    ui.insert("visibility".into(), visibility.into());
    let mut meta = serde_json::Map::new();
    meta.insert("ui".into(), ui.into());
    meta.into()
}

/// The `resources/read` answer for a View's URI: its html as an MCP App
/// page. Any other URI is not found.
pub(crate) fn view_resource(uri: &str) -> Result<rmcp::model::ResourceContents, rmcp::ErrorData> {
    let Some(&(uri, html)) = VIEWS.iter().find(|(known, _)| *known == uri) else {
        return Err(rmcp::ErrorData::resource_not_found(
            format!("no resource {uri}"),
            None,
        ));
    };
    let mut contents = rmcp::model::ResourceContents::text(html, uri);
    if let rmcp::model::ResourceContents::TextResourceContents {
        mime_type, meta, ..
    } = &mut contents
    {
        *mime_type = Some(UI_MIME.to_string());
        // No csp: the host's most restrictive default applies.
        *meta = serde_json::json!({ "ui": { "prefersBorder": true } })
            .as_object()
            .cloned()
            .map(Into::into);
    }
    Ok(contents)
}
