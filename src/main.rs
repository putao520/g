mod config;
mod error;
mod gateway;
mod server;

use std::net::SocketAddr;

use config::GatewayConfig;
use error::GatewayError;
use gateway::AppState;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), GatewayError> {
    let config = GatewayConfig::load()?;
    init_tracing(&config.gateway.log_level, &config.gateway.log_format);

    let listen_addr: SocketAddr = config
        .gateway
        .listen_addr
        .parse()
        .map_err(|err| GatewayError::config(format!("invalid listen_addr: {err}"), None))?;

    let state = AppState::new(config)?;
    let app = server::build_router(state);

    let listener = tokio::net::TcpListener::bind(listen_addr)
        .await
        .map_err(|err| GatewayError::config(format!("bind failed: {err}"), None))?;

    info!(%listen_addr, "gateway_started");

    axum::serve(listener, app).await.map_err(|err| {
        GatewayError::upstream(
            format!("server error: {err}"),
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "req_server".to_string(),
        )
    })
}

fn init_tracing(log_level: &str, log_format: &str) {
    let filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new(log_level))
        .unwrap_or_else(|_| EnvFilter::new("info"));

    if log_format.eq_ignore_ascii_case("pretty") {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    } else {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .with_current_span(false)
            .with_span_list(false)
            .init();
    }
}
