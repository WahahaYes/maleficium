//! Automation API over stdio: every tool validates its session root and
//! rejects escapes before touching the fs.
//!
//! Failures come back as tool errors (`isError: true`, the reason as text);
//! successes carry the typed record as `structuredContent` (the model and
//! text-only hosts read the same JSON in `content`).

use rmcp::{ServiceExt, tool_handler, transport::stdio};

use maleficium_core as core;

mod describe;
mod params;
mod tools;
mod views;

pub use params::WidgetCheckOut;
use views::{UI_EXTENSION, view_resource};

#[cfg(test)]
mod tests;

/// The MCP adapter: one `Core` for the life of the stdio session.
#[derive(Clone)]
pub(crate) struct Maleficium {
    pub(crate) cx: core::Core,
}

// Named explicitly: rmcp's default server info is its own crate name and
// version, since its env! expands inside rmcp.
#[tool_handler(name = "maleficium")]
impl rmcp::ServerHandler for Maleficium {
    fn get_info(&self) -> rmcp::model::ServerConfig {
        let mut extensions = rmcp::model::ExtensionCapabilities::new();
        extensions.insert(UI_EXTENSION.to_string(), serde_json::Map::new());
        rmcp::model::ServerConfig::new(
            rmcp::model::ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_extensions_with(extensions)
                .build(),
        )
        .with_server_info(rmcp::model::Implementation::new(
            "maleficium",
            env!("CARGO_PKG_VERSION"),
        ))
    }

    // Views are fetched by the URI a tool names, so they stay out of
    // `resources/list` (the default empty list).
    async fn read_resource(
        &self,
        request: rmcp::model::ReadResourceRequestParams,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ReadResourceResponse, rmcp::ErrorData> {
        Ok(rmcp::model::ReadResourceResult::new(vec![view_resource(&request.uri)?]).into())
    }
}

async fn run_stdio(cx: core::Core) -> anyhow::Result<()> {
    let service = Maleficium { cx }.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}

/// The stdio server on `cx` until the client hangs up: `maleficium --mcp`
/// and `maleficium-cli --mcp` both land here.
pub fn serve_stdio(cx: core::Core) -> anyhow::Result<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(run_stdio(cx))
}
