use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::sse::{Event, Sse};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream;
use g::app::{AppState, build_router};
use g::config::{DefaultRoute, GatewayConfig, GatewaySettings, ModelRoute};
use llm_converter::protocol::Protocol;
use serde_json::Value;
use tokio::sync::Mutex;

#[derive(Clone, Default)]
struct UpstreamState {
    last_model: Arc<Mutex<Option<String>>>,
}

#[tokio::test]
async fn health_and_ping_work() {
    let config = basic_config("http://127.0.0.1:9");
    let state = AppState::new(config).expect("state");
    let addr = spawn_app(build_router(state)).await;

    let client = reqwest::Client::new();

    let health = client
        .get(format!("http://{addr}/health"))
        .send()
        .await
        .expect("health response");
    assert_eq!(health.status(), StatusCode::OK);
    let health_json: Value = health.json().await.expect("health json");
    assert_eq!(health_json["status"], "ok");

    let ping = client
        .get(format!("http://{addr}/ping"))
        .send()
        .await
        .expect("ping response");
    assert_eq!(ping.status(), StatusCode::OK);
    assert_eq!(ping.text().await.expect("ping text"), "pong");
}

#[tokio::test]
async fn chat_proxy_routes_and_rewrites_model() {
    let upstream_state = UpstreamState::default();
    let upstream_addr = spawn_upstream(upstream_state.clone()).await;

    let config = GatewayConfig {
        models: vec![ModelRoute {
            pattern: "gpt-*".to_string(),
            vendor: "mock".to_string(),
            base_url: format!("http://{upstream_addr}"),
            protocol: Protocol::OpenAIChat,
            api_key: Some("sk-test".to_string()),
            api_key_env: None,
            model_name: Some("mapped-model".to_string()),
        }],
        gateway: GatewaySettings::default(),
        default: None,
    };

    let gateway_addr = spawn_app(build_router(AppState::new(config).expect("state"))).await;
    let client = reqwest::Client::new();

    let resp = client
        .post(format!("http://{gateway_addr}/v1/chat/completions"))
        .json(&serde_json::json!({
            "model": "gpt-4o",
            "messages": [{"role": "user", "content": "hello"}]
        }))
        .send()
        .await
        .expect("chat response");

    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("chat json");
    assert_eq!(body["choices"][0]["message"]["content"], "hi");

    let got_model = upstream_state.last_model.lock().await.clone();
    assert_eq!(got_model.as_deref(), Some("mapped-model"));
}

#[tokio::test]
async fn stream_request_returns_sse_and_done_marker() {
    let upstream_state = UpstreamState::default();
    let upstream_addr = spawn_upstream(upstream_state.clone()).await;

    let config = GatewayConfig {
        models: vec![ModelRoute {
            pattern: "gpt-*".to_string(),
            vendor: "mock".to_string(),
            base_url: format!("http://{upstream_addr}"),
            protocol: Protocol::OpenAIChat,
            api_key: Some("sk-test".to_string()),
            api_key_env: None,
            model_name: None,
        }],
        gateway: GatewaySettings::default(),
        default: None,
    };

    let gateway_addr = spawn_app(build_router(AppState::new(config).expect("state"))).await;
    let client = reqwest::Client::new();

    let resp = client
        .post(format!("http://{gateway_addr}/v1/chat/completions"))
        .json(&serde_json::json!({
            "model": "gpt-4o",
            "messages": [{"role": "user", "content": "hello"}],
            "stream": true
        }))
        .send()
        .await
        .expect("stream response");

    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(""),
        "text/event-stream"
    );

    let text = resp.text().await.expect("stream text");
    assert!(text.contains("data:"));
    assert!(text.contains("[DONE]"));
}

#[tokio::test]
async fn unknown_model_returns_model_not_found() {
    let config = GatewayConfig {
        models: vec![ModelRoute {
            pattern: "gpt-*".to_string(),
            vendor: "mock".to_string(),
            base_url: "http://127.0.0.1:9".to_string(),
            protocol: Protocol::OpenAIChat,
            api_key: Some("sk-test".to_string()),
            api_key_env: None,
            model_name: None,
        }],
        gateway: GatewaySettings::default(),
        default: None,
    };

    let gateway_addr = spawn_app(build_router(AppState::new(config).expect("state"))).await;
    let client = reqwest::Client::new();

    let resp = client
        .post(format!("http://{gateway_addr}/v1/chat/completions"))
        .json(&serde_json::json!({
            "model": "claude-3",
            "messages": [{"role": "user", "content": "hello"}]
        }))
        .send()
        .await
        .expect("response");

    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let json: Value = resp.json().await.expect("json");
    assert_eq!(json["error"]["code"], "MODEL_NOT_FOUND");
    assert!(json.get("request_id").is_some());
}

#[tokio::test]
async fn unsupported_path_returns_protocol_error() {
    let config = GatewayConfig {
        models: vec![ModelRoute {
            pattern: "*".to_string(),
            vendor: "mock".to_string(),
            base_url: "http://127.0.0.1:9".to_string(),
            protocol: Protocol::OpenAIChat,
            api_key: Some("sk-test".to_string()),
            api_key_env: None,
            model_name: None,
        }],
        gateway: GatewaySettings::default(),
        default: Some(DefaultRoute {
            vendor: "mock".to_string(),
            base_url: "http://127.0.0.1:9".to_string(),
            protocol: Protocol::OpenAIChat,
            api_key: Some("sk-test".to_string()),
            api_key_env: None,
            model_name: None,
        }),
    };

    let gateway_addr = spawn_app(build_router(AppState::new(config).expect("state"))).await;
    let client = reqwest::Client::new();

    let resp = client
        .post(format!("http://{gateway_addr}/v1/unknown"))
        .json(&serde_json::json!({ "model": "gpt-4o" }))
        .send()
        .await
        .expect("response");

    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let json: Value = resp.json().await.expect("json");
    assert_eq!(json["error"]["code"], "PROTOCOL_ERROR");
}

fn basic_config(base_url: &str) -> GatewayConfig {
    GatewayConfig {
        models: vec![ModelRoute {
            pattern: "*".to_string(),
            vendor: "mock".to_string(),
            base_url: base_url.to_string(),
            protocol: Protocol::OpenAIChat,
            api_key: Some("sk-test".to_string()),
            api_key_env: None,
            model_name: None,
        }],
        gateway: GatewaySettings::default(),
        default: None,
    }
}

async fn spawn_app(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind app");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve app");
    });
    addr
}

async fn spawn_upstream(state: UpstreamState) -> SocketAddr {
    async fn completions(
        State(state): State<UpstreamState>,
        Json(payload): Json<Value>,
    ) -> impl axum::response::IntoResponse {
        let model = payload
            .get("model")
            .and_then(|v| v.as_str())
            .map(std::string::ToString::to_string);
        *state.last_model.lock().await = model;

        let stream = payload
            .get("stream")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if stream {
            let events = vec![
                Ok::<_, std::convert::Infallible>(
                    Event::default().data(
                        serde_json::json!({
                            "id":"chatcmpl-stream",
                            "model":"gpt-4o",
                            "created":1,
                            "choices":[{"index":0,"delta":{"role":"assistant","content":"h"},"finish_reason":null}]
                        })
                        .to_string(),
                    ),
                ),
                Ok(Event::default().data("[DONE]")),
            ];
            Sse::new(stream::iter(events)).into_response()
        } else {
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "id":"chatcmpl-test",
                    "object":"chat.completion",
                    "created":1,
                    "model":"gpt-4o",
                    "choices":[{"index":0,"message":{"role":"assistant","content":"hi"},"finish_reason":"stop"}],
                    "usage":{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}
                })),
            )
                .into_response()
        }
    }

    let app = Router::new()
        .route("/v1/chat/completions", post(completions))
        .route("/health", get(|| async { "ok" }))
        .with_state(state);

    spawn_app(app).await
}

use axum::response::IntoResponse;
