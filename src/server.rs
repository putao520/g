use axum::routing::{any, get};
use axum::{Json, Router};
use serde::Serialize;

use crate::gateway::{AppState, proxy_handler};

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health_handler))
        .route("/ping", get(ping_handler))
        .route("/*path", any(proxy_handler))
        .with_state(state)
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
}

async fn health_handler() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

async fn ping_handler() -> &'static str {
    "pong"
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use llm_converter::Protocol;
    use tower::ServiceExt;

    use crate::config::{GatewayConfig, GatewaySettings, ModelRoute};

    use super::*;

    fn test_state() -> AppState {
        let cfg = GatewayConfig {
            models: vec![ModelRoute {
                pattern: "*".to_string(),
                vendor: "test".to_string(),
                base_url: "http://localhost:1".to_string(),
                protocol: Protocol::OpenAIChat,
                api_key_env: "X".to_string(),
            }],
            gateway: GatewaySettings::default(),
            default: None,
        };

        AppState::new(cfg).expect("state")
    }

    #[tokio::test]
    async fn health_endpoint_returns_ok_json() {
        let app = build_router(test_state());
        let req = Request::builder()
            .uri("/health")
            .method("GET")
            .body(Body::empty())
            .expect("request");

        let resp = app.oneshot(req).await.expect("response");
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn unknown_path_returns_404_protocol_error() {
        let app = build_router(test_state());
        let req = Request::builder()
            .uri("/v1/unknown")
            .method("POST")
            .body(Body::from("{}"))
            .expect("request");

        let resp = app.oneshot(req).await.expect("response");
        assert_eq!(resp.status(), axum::http::StatusCode::NOT_FOUND);
    }
}
