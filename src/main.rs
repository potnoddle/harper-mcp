mod engine;
mod server;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use axum::{Json, Router, routing::get};
use rmcp::ServiceExt;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use serde_json::json;
use tracing_subscriber::EnvFilter;

use crate::server::HarperMcpServer;

enum TransportMode {
    Stdio,
    Http(SocketAddr),
}

fn parse_mode() -> Result<Option<TransportMode>> {
    let mut args = std::env::args().skip(1);
    let mut http_addr: Option<String> = std::env::var("HARPER_MCP_HTTP")
        .ok()
        .filter(|v| !v.trim().is_empty());

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "harper-mcp {}\n\nUsage:\n  harper-mcp                  Run MCP server over stdio (default)\n  harper-mcp --http <ADDR>    Run MCP Streamable HTTP server on ADDR (e.g. 0.0.0.0:8080)\n  harper-mcp --version        Print version\n\nEnvironment:\n  HARPER_MCP_HTTP=<ADDR>      Alternative to --http <ADDR>\n  RUST_LOG=<LEVEL>            Logging filter written to stderr (default: info)",
                    env!("CARGO_PKG_VERSION")
                );
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("harper-mcp {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--http" => {
                let addr = args
                    .next()
                    .context("--http requires a bind address (e.g. 0.0.0.0:8080)")?;
                http_addr = Some(addr);
            }
            other if other.starts_with("--http=") => {
                http_addr = Some(other.trim_start_matches("--http=").to_owned());
            }
            other => bail!("Unknown argument '{other}'. Run with --help for usage."),
        }
    }

    match http_addr {
        Some(raw) => {
            let addr: SocketAddr = raw
                .parse()
                .with_context(|| format!("Invalid --http socket address '{raw}'"))?;
            Ok(Some(TransportMode::Http(addr)))
        }
        None => Ok(Some(TransportMode::Stdio)),
    }
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({
        "status": "ok",
        "service": "harper-mcp",
        "version": env!("CARGO_PKG_VERSION")
    }))
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("Shutdown signal received, stopping harper-mcp HTTP server");
}

#[tokio::main]
async fn main() -> Result<()> {
    // Log strictly to stderr so stdout remains reserved for MCP JSON-RPC frames in stdio mode.
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .init();

    let Some(mode) = parse_mode()? else {
        return Ok(());
    };

    let server = HarperMcpServer::new();

    match mode {
        TransportMode::Stdio => {
            tracing::info!("Starting harper-mcp (embedded harper-core engine) over stdio");
            let service = server.serve(rmcp::transport::stdio()).await?;
            service.waiting().await?;
        }
        TransportMode::Http(addr) => {
            let session_manager = Arc::new(LocalSessionManager::default());
            let mut http_config = StreamableHttpServerConfig::default();
            for host in [
                "localhost",
                "127.0.0.1",
                "[::1]",
                "0.0.0.0",
                "host.docker.internal",
                "harper-mcp",
            ] {
                if !http_config.allowed_hosts.iter().any(|h| h == host) {
                    http_config.allowed_hosts.push(host.to_owned());
                }
            }
            if let Ok(extra) = std::env::var("HARPER_MCP_ALLOWED_HOSTS") {
                for raw in extra.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if !http_config.allowed_hosts.iter().any(|h| h == raw) {
                        http_config.allowed_hosts.push(raw.to_owned());
                    }
                }
            }
            let mcp_service = StreamableHttpService::new(
                move || Ok(server.clone()),
                session_manager,
                http_config,
            );

            let router = Router::new()
                .route("/health", get(health))
                .nest_service("/mcp", mcp_service);

            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .with_context(|| format!("Failed to bind HTTP listener on {addr}"))?;

            tracing::info!("Starting harper-mcp Streamable HTTP server on http://{addr}/mcp");
            axum::serve(listener, router)
                .with_graceful_shutdown(shutdown_signal())
                .await?;
        }
    }

    Ok(())
}
