mod app;
mod config;
mod error;

use std::net::SocketAddr;

use app::{AppState, build_router};
use config::GatewayConfig;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("gateway startup failed: {err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), error::GatewayError> {
    let config = GatewayConfig::load()?;
    init_tracing(&config);

    let listen_addr = config.gateway.listen_addr.clone();
    let state = AppState::new(config)?;
    let app = build_router(state);

    let addr: SocketAddr = listen_addr
        .parse()
        .map_err(|e| error::GatewayError::Config(format!("invalid listen addr: {e}")))?;

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| error::GatewayError::Config(format!("bind failed: {e}")))?;

    tracing::info!(listen_addr = %listen_addr, "gateway started");
    axum::serve(listener, app)
        .await
        .map_err(|e| error::GatewayError::Upstream(e.to_string()))
}

fn init_tracing(config: &GatewayConfig) {
    let level = config.gateway.log_level.clone();
    let filter = EnvFilter::try_new(level).unwrap_or_else(|_| EnvFilter::new("info"));

    if config.gateway.log_format == "json" {
        tracing_subscriber::fmt()
            .json()
            .with_env_filter(filter)
            .with_current_span(false)
            .with_span_list(false)
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
}
