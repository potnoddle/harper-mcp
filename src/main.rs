mod engine;
mod server;

use anyhow::Result;
use rmcp::ServiceExt;
use tracing_subscriber::EnvFilter;

use crate::server::HarperMcpServer;

#[tokio::main]
async fn main() -> Result<()> {
    // Log strictly to stderr so stdout remains reserved for MCP JSON-RPC frames.
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    tracing::info!("Starting harper-mcp (embedded harper-core engine) over stdio");

    let service = HarperMcpServer::new()
        .serve(rmcp::transport::stdio())
        .await?;

    service.waiting().await?;
    Ok(())
}
