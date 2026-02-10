use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, to_bytes};
use axum::extract::{Query, Request, State};
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE, HOST, HeaderName, HeaderValue};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use futures_util::StreamExt;
use llm_converter::canonical::{ChatRequest, ChatResponse};
use llm_converter::client::{BackoffStrategy, Client, ClientError};
use llm_converter::converter::Converter;
use llm_converter::protocol::{Category, Protocol};
use llm_converter::protocol_routes::match_path;
use serde_json::Value;
use tokio_stream::wrappers::ReceiverStream;
use tracing::{error, info};
use uuid::Uuid;

use crate::config::{GatewayConfig, SelectedRoute};
use crate::error::GatewayError;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<GatewayConfig>,
    pub converter: Arc<llm_converter::LlmConverter>,
    pub http_client: reqwest::Client,
}

impl AppState {
    pub fn new(config: GatewayConfig) -> Result<Self, GatewayError> {
        let timeout = Duration::from_secs(config.gateway.upstream_timeout_secs);
        let http_client = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|e| GatewayError::Config(e.to_string()))?;
        Ok(Self {
            config: Arc::new(config),
            converter: Arc::new(llm_converter::LlmConverter::new(
                llm_converter::config::Config::default(),
            )),
            http_client,
        })
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/ping", get(ping))
        .route("/{*path}", any(proxy))
        .with_state(state)
}

async fn health() -> impl IntoResponse {
    (StatusCode::OK, Json(serde_json::json!({ "status": "ok" })))
}

async fn ping() -> impl IntoResponse {
    (StatusCode::OK, "pong")
}

async fn proxy(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    query: Query<HashMap<String, String>>,
    request: Request,
) -> Response {
    let request_id = headers
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(std::string::ToString::to_string)
        .unwrap_or_else(|| format!("req_{}", Uuid::new_v4().simple()));
    let start = Instant::now();

    let result = handle_proxy(state, method, uri, headers, query.0, request).await;
    match result {
        Ok((response, model, vendor, protocol, status)) => {
            info!(
                request_id = %request_id,
                model = %model.unwrap_or_else(|| "".to_string()),
                vendor = %vendor,
                protocol = %protocol,
                duration_ms = start.elapsed().as_millis() as u64,
                status_code = status,
                "Request completed"
            );
            attach_request_id(response, &request_id)
        }
        Err(err) => {
            error!(
                request_id = %request_id,
                duration_ms = start.elapsed().as_millis() as u64,
                error = %err,
                "Request failed"
            );
            err.into_response_with_id(request_id)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_proxy(
    state: AppState,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    query: HashMap<String, String>,
    request: Request,
) -> Result<(Response, Option<String>, String, String, u16), GatewayError> {
    let path = uri.path();
    let route_match =
        match_path(path).ok_or_else(|| GatewayError::UnsupportedPath(path.to_string()))?;

    let body_bytes = to_bytes(request.into_body(), 16 * 1024 * 1024)
        .await
        .map_err(|e| GatewayError::BadRequest(e.to_string()))?;

    let mut request_json: Option<Value> = if body_bytes.is_empty() {
        None
    } else {
        Some(
            serde_json::from_slice::<Value>(&body_bytes)
                .map_err(|e| GatewayError::BadRequest(format!("invalid json body: {e}")))?,
        )
    };

    let model = extract_model(request_json.as_ref(), &query);
    let selected = state.config.select_route(model.as_deref())?;

    let is_stream = request_json
        .as_ref()
        .map(is_stream_request)
        .unwrap_or(false);

    let response = match route_match.category {
        Category::Chat => {
            proxy_chat(
                &state,
                &route_match.protocol,
                &selected,
                &method,
                path,
                headers,
                &mut request_json,
                is_stream,
            )
            .await?
        }
        _ => {
            proxy_non_chat(
                &state,
                &route_match.protocol,
                route_match.category,
                &selected,
                &method,
                path,
                headers,
                request_json,
            )
            .await?
        }
    };

    let status = response.status().as_u16();
    Ok((
        response,
        model,
        selected.vendor,
        selected.protocol.to_string(),
        status,
    ))
}

async fn proxy_chat(
    state: &AppState,
    source_protocol: &Protocol,
    selected: &SelectedRoute,
    _method: &Method,
    _path: &str,
    _headers: HeaderMap,
    request_json: &mut Option<Value>,
    is_stream: bool,
) -> Result<Response, GatewayError> {
    let mut body = request_json
        .take()
        .ok_or_else(|| GatewayError::BadRequest("chat request body is required".to_string()))?;

    // 保存原始模型名，用于响应时恢复
    let original_model = body
        .get("model")
        .and_then(|v| v.as_str())
        .map(std::string::ToString::to_string);

    apply_model_mapping(&mut body, selected.mapped_model_name.as_deref());
    let body_bytes =
        serde_json::to_vec(&body).map_err(|e| GatewayError::BadRequest(e.to_string()))?;

    let request_bytes = if *source_protocol == selected.protocol {
        body_bytes
    } else {
        state
            .converter
            .convert_chat_request(*source_protocol, selected.protocol, &body_bytes)
            .map_err(|e| GatewayError::Protocol(e.to_string()))?
    };

    let chat_request =
        llm_converter::semantic::chat::parse_chat_request(selected.protocol, &request_bytes)
            .map_err(|e| GatewayError::Protocol(e.to_string()))?;

    let client = build_chat_client(state, selected)?;

    if is_stream {
        return proxy_chat_stream(
            state,
            source_protocol,
            selected,
            &client,
            &chat_request,
            original_model,
        )
        .await;
    }

    let upstream = client.chat(&chat_request).await.map_err(map_client_error)?;

    let mut response_body = if *source_protocol == selected.protocol {
        llm_converter::semantic::chat::build_chat_response(*source_protocol, &upstream)
            .map_err(|e| GatewayError::Protocol(e.to_string()))?
    } else {
        build_chat_response_with_converter(state, selected.protocol, *source_protocol, &upstream)?
    };
    // 恢复原始模型名
    restore_model_in_response(&mut response_body, original_model.as_deref());

    Ok((
        StatusCode::OK,
        [(CONTENT_TYPE, HeaderValue::from_static("application/json"))],
        response_body,
    )
        .into_response())
}

async fn proxy_chat_stream(
    state: &AppState,
    source_protocol: &Protocol,
    selected: &SelectedRoute,
    client: &Client,
    chat_request: &ChatRequest,
    original_model: Option<String>,
) -> Result<Response, GatewayError> {
    let mut upstream_stream = client
        .chat_stream(chat_request)
        .await
        .map_err(map_client_error)?;

    let (tx, rx) = tokio::sync::mpsc::channel::<Result<bytes::Bytes, std::io::Error>>(32);
    let converter = state.converter.clone();
    let from_protocol = selected.protocol;
    let to_protocol = *source_protocol;

    tokio::spawn(async move {
        while let Some(item) = upstream_stream.next().await {
            let chunk = match item {
                Ok(chunk) => chunk,
                Err(err) => {
                    let _ = tx
                        .send(Ok(bytes::Bytes::from(format!(
                            "data: {{\"error\":\"{}\"}}\n\n",
                            err
                        ))))
                        .await;
                    break;
                }
            };

            let mut payload = match convert_stream_chunk(&converter, from_protocol, to_protocol, chunk)
            {
                Ok(data) => data,
                Err(err) => {
                    let _ = tx
                        .send(Ok(bytes::Bytes::from(format!(
                            "data: {{\"error\":\"{}\"}}\n\n",
                            err
                        ))))
                        .await;
                    break;
                }
            };

            // 恢复流式响应中的模型名
            if let Some(ref model) = original_model {
                restore_model_in_json_str(&mut payload, model);
            }

            if tx
                .send(Ok(bytes::Bytes::from(format!("data: {}\n\n", payload))))
                .await
                .is_err()
            {
                return;
            }
        }

        let _ = tx.send(Ok(bytes::Bytes::from("data: [DONE]\n\n"))).await;
    });

    let stream = ReceiverStream::new(rx);
    Ok((
        StatusCode::OK,
        [
            (CONTENT_TYPE, HeaderValue::from_static("text/event-stream")),
            (
                HeaderName::from_static("cache-control"),
                HeaderValue::from_static("no-cache"),
            ),
            (
                HeaderName::from_static("connection"),
                HeaderValue::from_static("keep-alive"),
            ),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}

#[allow(clippy::too_many_arguments)]
async fn proxy_non_chat(
    state: &AppState,
    source_protocol: &Protocol,
    category: Category,
    selected: &SelectedRoute,
    method: &Method,
    path: &str,
    headers: HeaderMap,
    request_json: Option<Value>,
) -> Result<Response, GatewayError> {
    let mut body = request_json.unwrap_or(Value::Null);
    if !body.is_null() {
        apply_model_mapping(&mut body, selected.mapped_model_name.as_deref());
    }
    let raw_body = if body.is_null() {
        Vec::new()
    } else {
        serde_json::to_vec(&body).map_err(|e| GatewayError::BadRequest(e.to_string()))?
    };

    let converted = if *source_protocol == selected.protocol || raw_body.is_empty() {
        raw_body
    } else {
        convert_request_by_category(
            state,
            category,
            *source_protocol,
            selected.protocol,
            &raw_body,
        )?
    };

    let url = format!("{}{}", selected.base_url.trim_end_matches('/'), path);
    let mut retries = 0u32;
    loop {
        let mut req = state.http_client.request(method.clone(), &url);
        req = req.headers(filter_headers(&headers));
        if let Some(api_key) = &selected.api_key {
            req = req.header("authorization", format!("Bearer {}", api_key));
        }
        if !converted.is_empty() {
            req = req.body(converted.clone());
        }

        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                let header_map = resp.headers().clone();
                let bytes = resp
                    .bytes()
                    .await
                    .map_err(|e| GatewayError::Upstream(e.to_string()))?;
                let out = if status.is_success()
                    && *source_protocol != selected.protocol
                    && !bytes.is_empty()
                {
                    convert_response_by_category(
                        state,
                        category,
                        selected.protocol,
                        *source_protocol,
                        &bytes,
                    )?
                } else {
                    bytes.to_vec()
                };

                let mut response = (status, out).into_response();
                copy_response_headers(&header_map, response.headers_mut());
                return Ok(response);
            }
            Err(err) => {
                if err.is_timeout() {
                    return Err(GatewayError::Timeout);
                }
                if retries < state.config.gateway.upstream_max_retries {
                    retries += 1;
                    tokio::time::sleep(Duration::from_millis(
                        state.config.gateway.retry_backoff_ms,
                    ))
                    .await;
                    continue;
                }
                return Err(GatewayError::Upstream(err.to_string()));
            }
        }
    }
}

fn build_chat_client(state: &AppState, selected: &SelectedRoute) -> Result<Client, GatewayError> {
    let mut builder = Client::builder()
        .base_url(selected.base_url.clone())
        .protocol(selected.protocol)
        .timeout(Duration::from_secs(
            state.config.gateway.upstream_timeout_secs,
        ))
        .max_retries(state.config.gateway.upstream_max_retries)
        .retry_backoff(BackoffStrategy::Fixed {
            delay_ms: state.config.gateway.retry_backoff_ms,
        });

    if let Some(key) = &selected.api_key {
        builder = builder.api_key(key.clone());
    }

    builder
        .build()
        .map_err(|e| GatewayError::Config(format!("client build failed: {e}")))
}

fn convert_request_by_category(
    state: &AppState,
    category: Category,
    from: Protocol,
    to: Protocol,
    body: &[u8],
) -> Result<Vec<u8>, GatewayError> {
    let result = match category {
        Category::Embeddings => state.converter.convert_embeddings_request(from, to, body),
        Category::Rerank => state.converter.convert_rerank_request(from, to, body),
        Category::Image => state.converter.convert_image_request(from, to, body),
        Category::Audio => state.converter.convert_audio_request(from, to, body),
        Category::Music => state.converter.convert_music_request(from, to, body),
        Category::Realtime => {
            return Err(GatewayError::Protocol(
                "realtime proxy is not supported".to_string(),
            ));
        }
        Category::Chat => state.converter.convert_chat_request(from, to, body),
    };

    result.map_err(|e| GatewayError::Protocol(e.to_string()))
}

fn convert_response_by_category(
    state: &AppState,
    category: Category,
    from: Protocol,
    to: Protocol,
    body: &[u8],
) -> Result<Vec<u8>, GatewayError> {
    let result = match category {
        Category::Embeddings => state.converter.convert_embeddings_response(from, to, body),
        Category::Rerank => state.converter.convert_rerank_response(from, to, body),
        Category::Image => state.converter.convert_image_response(from, to, body),
        Category::Audio => state.converter.convert_audio_response(from, to, body),
        Category::Music => state.converter.convert_music_response(from, to, body),
        Category::Realtime => {
            return Err(GatewayError::Protocol(
                "realtime proxy is not supported".to_string(),
            ));
        }
        Category::Chat => state.converter.convert_chat_response(from, to, body),
    };

    result.map_err(|e| GatewayError::Protocol(e.to_string()))
}

fn map_client_error(err: ClientError) -> GatewayError {
    match err {
        ClientError::Timeout => GatewayError::Timeout,
        ClientError::Http { message, .. } => GatewayError::Upstream(message),
        ClientError::Api { message, .. } => GatewayError::Upstream(message),
        ClientError::Conversion { detail, .. } => GatewayError::Protocol(detail),
        ClientError::Io(e) => GatewayError::Upstream(e.to_string()),
        ClientError::Json { detail, .. } => GatewayError::Protocol(detail),
    }
}

fn apply_model_mapping(payload: &mut Value, mapped_model_name: Option<&str>) {
    if let Some(model_name) = mapped_model_name {
        if let Some(object) = payload.as_object_mut() {
            object.insert("model".to_string(), Value::String(model_name.to_string()));
        }
    }
}

fn extract_model(payload: Option<&Value>, query: &HashMap<String, String>) -> Option<String> {
    if let Some(model) = query.get("model") {
        return Some(model.clone());
    }

    payload
        .and_then(|v| v.get("model"))
        .and_then(|v| v.as_str())
        .map(std::string::ToString::to_string)
}

fn is_stream_request(payload: &Value) -> bool {
    payload
        .get("stream")
        .map(|v| match v {
            Value::Bool(flag) => *flag,
            Value::String(s) => s.eq_ignore_ascii_case("true"),
            _ => false,
        })
        .unwrap_or(false)
}

fn build_chat_response_with_converter(
    state: &AppState,
    from: Protocol,
    to: Protocol,
    resp: &ChatResponse,
) -> Result<Vec<u8>, GatewayError> {
    let upstream = llm_converter::semantic::chat::build_chat_response(from, resp)
        .map_err(|e| GatewayError::Protocol(e.to_string()))?;
    state
        .converter
        .convert_chat_response(from, to, &upstream)
        .map_err(|e| GatewayError::Protocol(e.to_string()))
}

fn convert_stream_chunk(
    converter: &llm_converter::LlmConverter,
    from: Protocol,
    to: Protocol,
    chunk: ChatResponse,
) -> Result<String, GatewayError> {
    if from == to {
        let bytes = llm_converter::semantic::chat::build_chat_response(to, &chunk)
            .map_err(|e| GatewayError::Protocol(e.to_string()))?;
        return String::from_utf8(bytes).map_err(|e| GatewayError::Protocol(e.to_string()));
    }

    let upstream = llm_converter::semantic::chat::build_chat_response(from, &chunk)
        .map_err(|e| GatewayError::Protocol(e.to_string()))?;
    let converted = converter
        .convert_chat_response(from, to, &upstream)
        .map_err(|e| GatewayError::Protocol(e.to_string()))?;
    String::from_utf8(converted).map_err(|e| GatewayError::Protocol(e.to_string()))
}

fn filter_headers(input: &HeaderMap) -> HeaderMap {
    let mut out = HeaderMap::new();
    for (k, v) in input {
        if k == HOST || k == CONTENT_LENGTH {
            continue;
        }
        out.insert(k, v.clone());
    }
    out
}

fn copy_response_headers(from: &HeaderMap, to: &mut HeaderMap) {
    for (key, value) in from {
        if key == CONTENT_LENGTH {
            continue;
        }
        to.insert(key, value.clone());
    }
}

fn attach_request_id(mut response: Response, request_id: &str) -> Response {
    if let Ok(val) = HeaderValue::from_str(request_id) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-request-id"), val);
    }
    response
}

/// 在响应字节数组中恢复模型名为原始模型名
fn restore_model_in_response(body: &mut Vec<u8>, original_model: Option<&str>) {
    if let Some(model) = original_model {
        if let Ok(mut json) = serde_json::from_slice::<Value>(body) {
            if let Some(obj) = json.as_object_mut() {
                obj.insert("model".to_string(), Value::String(model.to_string()));
                *body = serde_json::to_vec(&json).unwrap_or_default();
            }
        }
    }
}

/// 在 JSON 字符串中恢复模型名为原始模型名（用于流式响应）
fn restore_model_in_json_str(json_str: &mut String, original_model: &str) {
    if let Ok(mut value) = serde_json::from_str::<Value>(json_str) {
        if let Some(obj) = value.as_object_mut() {
            obj.insert("model".to_string(), Value::String(original_model.to_string()));
            *json_str = serde_json::to_string(&value).unwrap_or_else(|_| json_str.clone());
        }
    }
}
