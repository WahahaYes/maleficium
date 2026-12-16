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

pub use params::WidgetCheckOut;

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
        rmcp::model::ServerConfig::new(
            rmcp::model::ServerCapabilities::builder()
                .enable_tools()
                .build(),
        )
        .with_server_info(rmcp::model::Implementation::new(
            "maleficium",
            env!("CARGO_PKG_VERSION"),
        ))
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
