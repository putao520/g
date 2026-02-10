use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use async_stream::stream;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{OriginalUri, Query, State};
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE, HOST, HeaderName, HeaderValue};
use axum::http::{HeaderMap, Method, Request, StatusCode, Uri};
use axum::response::Response;
use futures::StreamExt;
use llm_converter::protocol_routes;
use llm_converter::{Category, Config, Converter, LlmConverter, Protocol};
use reqwest::Url;
use serde_json::Value;
use tracing::{error, info};

use crate::config::{GatewayConfig, GatewaySettings};
use crate::error::GatewayError;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<RwLock<GatewayConfig>>,
    pub converter: Arc<LlmConverter>,
    pub http_client: reqwest::Client,
}

impl AppState {
    pub fn new(config: GatewayConfig) -> Result<Self, GatewayError> {
        let timeout = Duration::from_secs(config.gateway.upstream_timeout_secs);
        let http_client = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|err| {
                GatewayError::config(format!("failed to build http client: {err}"), None)
            })?;

        Ok(Self {
            config: Arc::new(RwLock::new(config)),
            converter: Arc::new(LlmConverter::new(Config::default())),
            http_client,
        })
    }
}

pub async fn proxy_handler(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
    OriginalUri(original_uri): OriginalUri,
    request: Request<Body>,
) -> Result<Response, GatewayError> {
    let start = Instant::now();
    let (parts, body_stream) = request.into_parts();
    let request_id = request_id_from_headers(&parts.headers);
    let method = parts.method.clone();
    let path = original_uri.path().to_string();

    let route_match = protocol_routes::match_path(&path).ok_or_else(|| {
        GatewayError::protocol_not_found(format!("unsupported path: {path}"), request_id.clone())
            .with_request_id(request_id.clone())
    })?;

    let body = to_bytes(body_stream, usize::MAX).await.map_err(|err| {
        GatewayError::protocol(
            format!("failed to read request body: {err}"),
            request_id.clone(),
        )
    })?;

    let model = extract_model(&body, &query);
    let (resolved, settings) = {
        let cfg = state
            .config
            .read()
            .map_err(|_| GatewayError::config("config lock poisoned", None))?;

        let resolved = if let Some(model_name) = model.as_deref() {
            cfg.resolve_route(model_name).ok_or_else(|| {
                GatewayError::model_not_found(model_name, cfg.patterns(), request_id.clone())
            })?
        } else if let Some(default_route) = cfg.default.as_ref() {
            crate::config::ResolvedRoute {
                pattern: "<default>".to_string(),
                vendor: default_route.vendor.clone(),
                base_url: default_route.base_url.clone(),
                protocol: default_route.protocol,
                api_key_env: default_route.api_key_env.clone(),
            }
        } else {
            return Err(GatewayError::protocol(
                "model is required in request body or query parameter",
                request_id.clone(),
            ));
        };

        (resolved, cfg.gateway.clone())
    };

    if route_match.category != resolved.protocol.category() {
        return Err(GatewayError::protocol(
            format!(
                "protocol category mismatch: client={}, target={}",
                route_match.category,
                resolved.protocol.category()
            ),
            request_id,
        ));
    }

    let source_protocol = route_match.protocol;
    let target_protocol = resolved.protocol;
    let is_stream = detect_stream(&body);

    let upstream_body = if source_protocol == target_protocol {
        body.to_vec()
    } else {
        convert_request(
            &state.converter,
            route_match.category,
            source_protocol,
            target_protocol,
            &body,
            &request_id,
        )?
    };

    let upstream_url = build_upstream_url(&resolved.base_url, &original_uri, target_protocol)
        .map_err(|err| GatewayError::protocol(err, request_id.clone()))?;

    let upstream_headers = build_upstream_headers(
        &parts.headers,
        target_protocol,
        std::env::var(&resolved.api_key_env).map_err(|_| {
            GatewayError::config(
                format!("missing api key env: {}", resolved.api_key_env),
                None,
            )
            .with_request_id(request_id.clone())
        })?,
    )
    .map_err(|err| GatewayError::config(err, None).with_request_id(request_id.clone()))?;

    let upstream_response = execute_upstream_request(
        &state.http_client,
        method.clone(),
        upstream_url,
        upstream_headers,
        upstream_body,
        &settings,
        &request_id,
    )
    .await?;

    let status = upstream_response.status();
    let upstream_resp_headers = upstream_response.headers().clone();

    let response = if is_stream && route_match.category == Category::Chat {
        handle_stream_response(
            upstream_response,
            source_protocol,
            target_protocol,
            route_match.category,
            state.converter.clone(),
            request_id.clone(),
        )
    } else {
        handle_non_stream_response(
            upstream_response,
            status,
            &upstream_resp_headers,
            source_protocol,
            target_protocol,
            route_match.category,
            &state.converter,
            request_id.clone(),
        )
        .await?
    };

    info!(
        request_id = %request_id,
        method = %method,
        path = %path,
        model = %model.as_deref().unwrap_or("<none>"),
        matched_pattern = %resolved.pattern,
        vendor = %resolved.vendor,
        target_protocol = %target_protocol,
        source_protocol = %source_protocol,
        status_code = %response.status().as_u16(),
        duration_ms = %start.elapsed().as_millis(),
        "request_completed"
    );

    Ok(response)
}

pub fn extract_model(body: &[u8], query: &HashMap<String, String>) -> Option<String> {
    if let Ok(value) = serde_json::from_slice::<Value>(body) {
        if let Some(model) = value.get("model").and_then(Value::as_str) {
            let model = model.trim();
            if !model.is_empty() {
                return Some(model.to_string());
            }
        }
    }

    query.get("model").and_then(|m| {
        let trimmed = m.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

pub fn detect_stream(body: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return false;
    };

    let Some(stream) = value.get("stream") else {
        return false;
    };

    match stream {
        Value::Bool(v) => *v,
        Value::String(v) => v.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

async fn handle_non_stream_response(
    upstream_response: reqwest::Response,
    status: StatusCode,
    upstream_headers: &HeaderMap,
    source_protocol: Protocol,
    target_protocol: Protocol,
    category: Category,
    converter: &LlmConverter,
    request_id: String,
) -> Result<Response, GatewayError> {
    let bytes = upstream_response
        .bytes()
        .await
        .map_err(|err| map_reqwest_err(err, request_id.clone()))?;

    if !status.is_success() {
        return Err(map_upstream_status_error(status, &bytes, request_id));
    }

    let response_body = if source_protocol == target_protocol {
        bytes.to_vec()
    } else {
        convert_response(
            converter,
            category,
            target_protocol,
            source_protocol,
            &bytes,
            &request_id,
        )?
    };

    let mut response = Response::builder().status(status);
    for (name, value) in filter_response_headers(upstream_headers) {
        response = response.header(name, value);
    }
    response.body(Body::from(response_body)).map_err(|err| {
        GatewayError::upstream(
            format!("failed to build response: {err}"),
            StatusCode::BAD_GATEWAY,
            request_id,
        )
    })
}

fn handle_stream_response(
    upstream_response: reqwest::Response,
    source_protocol: Protocol,
    target_protocol: Protocol,
    category: Category,
    converter: Arc<LlmConverter>,
    request_id: String,
) -> Response {
    let mut response = Response::builder().status(StatusCode::OK);
    response = response
        .header(CONTENT_TYPE, "text/event-stream")
        .header("Cache-Control", "no-cache")
        .header("Connection", "keep-alive");

    if source_protocol == target_protocol {
        let stream = upstream_response
            .bytes_stream()
            .map(|item| item.map_err(|err| std::io::Error::other(err.to_string())));

        return response
            .body(Body::from_stream(stream))
            .unwrap_or_else(|_| Response::new(Body::from("stream response build error")));
    }

    let mut upstream_stream = upstream_response.bytes_stream();
    let mapped = stream! {
        let mut buf: Vec<u8> = Vec::new();
        while let Some(item) = upstream_stream.next().await {
            let chunk = match item {
                Ok(chunk) => chunk,
                Err(err) => {
                    yield Err::<Bytes, std::io::Error>(std::io::Error::other(err.to_string()));
                    return;
                }
            };
            buf.extend_from_slice(&chunk);

            while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                let mut line = buf.drain(..=pos).collect::<Vec<u8>>();
                if matches!(line.last(), Some(b'\n')) {
                    line.pop();
                }
                if matches!(line.last(), Some(b'\r')) {
                    line.pop();
                }

                if line.is_empty() {
                    yield Ok::<Bytes, std::io::Error>(Bytes::from_static(b"\n"));
                    continue;
                }

                let line_str = String::from_utf8_lossy(&line);
                if !line_str.starts_with("data:") {
                    yield Ok::<Bytes, std::io::Error>(Bytes::from(line));
                    yield Ok::<Bytes, std::io::Error>(Bytes::from_static(b"\n"));
                    continue;
                }

                let payload = line_str.trim_start_matches("data:").trim();
                if payload.is_empty() {
                    continue;
                }

                if payload == "[DONE]" {
                    yield Ok::<Bytes, std::io::Error>(Bytes::from_static(b"data: [DONE]\n\n"));
                    continue;
                }

                if category == Category::Chat {
                    let converted = match convert_response(
                        &converter,
                        category,
                        target_protocol,
                        source_protocol,
                        payload.as_bytes(),
                        &request_id,
                    )
                    {
                        Ok(v) => v,
                        Err(err) => {
                            yield Err::<Bytes, std::io::Error>(std::io::Error::other(err.to_string()));
                            return;
                        }
                    };
                    let mut out = b"data: ".to_vec();
                    out.extend_from_slice(&converted);
                    out.extend_from_slice(b"\n\n");
                    yield Ok::<Bytes, std::io::Error>(Bytes::from(out));
                } else {
                    let mut out = b"data: ".to_vec();
                    out.extend_from_slice(payload.as_bytes());
                    out.extend_from_slice(b"\n\n");
                    yield Ok::<Bytes, std::io::Error>(Bytes::from(out));
                }
            }
        }
    };

    response
        .body(Body::from_stream(mapped))
        .unwrap_or_else(|_| Response::new(Body::from("stream response build error")))
}

async fn execute_upstream_request(
    http_client: &reqwest::Client,
    method: Method,
    url: String,
    headers: HeaderMap,
    body: Vec<u8>,
    settings: &GatewaySettings,
    request_id: &str,
) -> Result<reqwest::Response, GatewayError> {
    let mut retries = 0;
    loop {
        let mut req = http_client
            .request(method.clone(), &url)
            .headers(headers.clone())
            .body(body.clone())
            .timeout(Duration::from_secs(settings.upstream_timeout_secs));

        req = req.header("x-request-id", request_id);

        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                if should_retry_status(status) && retries < settings.upstream_max_retries {
                    retries += 1;
                    tokio::time::sleep(Duration::from_millis(settings.retry_backoff_ms)).await;
                    continue;
                }
                return Ok(resp);
            }
            Err(err) => {
                if err.is_timeout() {
                    if retries < settings.upstream_max_retries {
                        retries += 1;
                        tokio::time::sleep(Duration::from_millis(settings.retry_backoff_ms)).await;
                        continue;
                    }
                    return Err(GatewayError::timeout(
                        format!("upstream request timeout: {err}"),
                        request_id.to_string(),
                    ));
                }

                if retries < settings.upstream_max_retries {
                    retries += 1;
                    tokio::time::sleep(Duration::from_millis(settings.retry_backoff_ms)).await;
                    continue;
                }

                error!(request_id = %request_id, error = %err, "upstream request failed");
                return Err(GatewayError::upstream(
                    format!("upstream request failed: {err}"),
                    StatusCode::BAD_GATEWAY,
                    request_id.to_string(),
                ));
            }
        }
    }
}

fn should_retry_status(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS
        || status == StatusCode::SERVICE_UNAVAILABLE
        || status == StatusCode::GATEWAY_TIMEOUT
        || status.is_server_error()
}

fn build_upstream_url(
    base_url: &str,
    original_uri: &Uri,
    target_protocol: Protocol,
) -> Result<String, String> {
    let mut url = Url::parse(base_url).map_err(|err| format!("invalid base_url: {err}"))?;

    let path = map_target_path(original_uri.path(), target_protocol);
    url.set_path(path.as_str());

    if let Some(query) = original_uri.query() {
        url.set_query(Some(query));
    }

    Ok(url.to_string())
}

fn map_target_path(original_path: &str, target_protocol: Protocol) -> String {
    let mapped = match target_protocol {
        Protocol::OpenAIChat => "/v1/chat/completions",
        Protocol::OpenAIResponses => "/v1/chat/responses",
        Protocol::AnthropicMessages | Protocol::ClaudeCode => "/v1/messages",
        Protocol::GeminiChat => "/v1beta/models/gemini:generateContent",
        Protocol::OllamaChat => "/api/chat",
        Protocol::OpenAIEmbeddings => "/v1/embeddings",
        Protocol::HuggingFaceEmbeddings => "/v1/hf/embeddings",
        Protocol::CohereEmbeddings => "/v1/cohere/embeddings",
        Protocol::JinaRerank => "/v1/rerank/jina",
        Protocol::HuggingFaceRerank => "/v1/rerank/hf",
        Protocol::CohereRerank => "/v1/rerank",
        Protocol::OpenAIImage => "/v1/images/generations",
        Protocol::StableDiffusion => "/v1/sd/generate",
        Protocol::ReplicateImage => "/v1/replicate/image",
        Protocol::MidjourneyImage => "/v1/midjourney",
        Protocol::OpenAIAudio => "/v1/audio/transcriptions",
        Protocol::SunoAudio => "/v1/suno",
        Protocol::MinimaxMusic15 => "/v1/music_generation",
        Protocol::OpenAIRealtime => "/v1/realtime",
    };

    if original_path == "/" {
        mapped.to_string()
    } else {
        mapped.to_string()
    }
}

fn build_upstream_headers(
    incoming: &HeaderMap,
    target_protocol: Protocol,
    api_key: String,
) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();

    for (name, value) in incoming {
        if should_skip_request_header(name) {
            continue;
        }
        headers.insert(name, value.clone());
    }

    headers.insert(
        HeaderName::from_static("user-agent"),
        HeaderValue::from_static("g-ai-gateway/0.1.0"),
    );

    let is_json = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.contains("application/json"))
        .unwrap_or(true);

    if is_json {
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    }

    match target_protocol {
        Protocol::AnthropicMessages => {
            headers.remove("authorization");
            headers.insert(
                HeaderName::from_static("x-api-key"),
                HeaderValue::from_str(&api_key).map_err(|err| err.to_string())?,
            );
            headers.insert(
                HeaderName::from_static("anthropic-version"),
                HeaderValue::from_static("2023-06-01"),
            );
        }
        Protocol::ClaudeCode => {
            let auth = format!("Bearer {api_key}");
            headers.insert(
                HeaderName::from_static("authorization"),
                HeaderValue::from_str(&auth).map_err(|err| err.to_string())?,
            );
            headers.insert(
                HeaderName::from_static("anthropic-version"),
                HeaderValue::from_static("2023-06-01"),
            );
            headers.insert(
                HeaderName::from_static("anthropic-beta"),
                HeaderValue::from_static("advanced-tool-use-2025-11-20"),
            );
        }
        _ => {
            if !api_key.trim().is_empty() {
                let auth = format!("Bearer {api_key}");
                headers.insert(
                    HeaderName::from_static("authorization"),
                    HeaderValue::from_str(&auth).map_err(|err| err.to_string())?,
                );
            }
        }
    }

    Ok(headers)
}

fn should_skip_request_header(name: &HeaderName) -> bool {
    name == HOST
        || name == CONTENT_LENGTH
        || name.as_str().eq_ignore_ascii_case("connection")
        || name.as_str().eq_ignore_ascii_case("keep-alive")
        || name.as_str().eq_ignore_ascii_case("proxy-authenticate")
        || name.as_str().eq_ignore_ascii_case("proxy-authorization")
        || name.as_str().eq_ignore_ascii_case("te")
        || name.as_str().eq_ignore_ascii_case("trailer")
        || name.as_str().eq_ignore_ascii_case("transfer-encoding")
        || name.as_str().eq_ignore_ascii_case("upgrade")
}

fn filter_response_headers(headers: &HeaderMap) -> Vec<(HeaderName, HeaderValue)> {
    headers
        .iter()
        .filter_map(|(name, value)| {
            if should_skip_response_header(name) {
                return None;
            }
            Some((name.clone(), value.clone()))
        })
        .collect()
}

fn should_skip_response_header(name: &HeaderName) -> bool {
    name == CONTENT_LENGTH
        || name.as_str().eq_ignore_ascii_case("connection")
        || name.as_str().eq_ignore_ascii_case("transfer-encoding")
}

fn convert_request(
    converter: &LlmConverter,
    category: Category,
    from: Protocol,
    to: Protocol,
    input: &[u8],
    request_id: &str,
) -> Result<Vec<u8>, GatewayError> {
    let result = match category {
        Category::Chat => converter.convert_chat_request(from, to, input),
        Category::Embeddings => converter.convert_embeddings_request(from, to, input),
        Category::Rerank => converter.convert_rerank_request(from, to, input),
        Category::Image => converter.convert_image_request(from, to, input),
        Category::Audio => converter.convert_audio_request(from, to, input),
        Category::Music => converter.convert_music_request(from, to, input),
        Category::Realtime => {
            return Err(GatewayError::protocol(
                "realtime conversion is not supported over HTTP proxy",
                request_id.to_string(),
            ));
        }
    };

    result.map_err(|err| {
        GatewayError::protocol(
            format!("request conversion failed ({from} -> {to}): {err}"),
            request_id.to_string(),
        )
    })
}

fn convert_response(
    converter: &LlmConverter,
    category: Category,
    from: Protocol,
    to: Protocol,
    input: &[u8],
    request_id: &str,
) -> Result<Vec<u8>, GatewayError> {
    let result = match category {
        Category::Chat => converter.convert_chat_response(from, to, input),
        Category::Embeddings => converter.convert_embeddings_response(from, to, input),
        Category::Rerank => converter.convert_rerank_response(from, to, input),
        Category::Image => converter.convert_image_response(from, to, input),
        Category::Audio => converter.convert_audio_response(from, to, input),
        Category::Music => converter.convert_music_response(from, to, input),
        Category::Realtime => {
            return Err(GatewayError::protocol(
                "realtime conversion is not supported over HTTP proxy",
                request_id.to_string(),
            ));
        }
    };

    result.map_err(|err| {
        GatewayError::protocol(
            format!("response conversion failed ({from} -> {to}): {err}"),
            request_id.to_string(),
        )
    })
}

fn map_upstream_status_error(status: StatusCode, body: &[u8], request_id: String) -> GatewayError {
    let message = String::from_utf8_lossy(body).trim().to_string();
    let msg = if message.is_empty() {
        format!("upstream returned status {}", status.as_u16())
    } else {
        message
    };

    if status == StatusCode::TOO_MANY_REQUESTS {
        return GatewayError::rate_limit(msg, request_id);
    }

    if status == StatusCode::GATEWAY_TIMEOUT {
        return GatewayError::timeout(msg, request_id);
    }

    let mapped = if status.is_server_error() {
        StatusCode::BAD_GATEWAY
    } else {
        status
    };

    GatewayError::upstream(msg, mapped, request_id)
}

fn map_reqwest_err(err: reqwest::Error, request_id: String) -> GatewayError {
    if err.is_timeout() {
        GatewayError::timeout(format!("upstream timeout: {err}"), request_id)
    } else {
        GatewayError::upstream(
            format!("upstream read error: {err}"),
            StatusCode::BAD_GATEWAY,
            request_id,
        )
    }
}

fn request_id_from_headers(headers: &HeaderMap) -> String {
    if let Some(id) = headers.get("x-request-id").and_then(|v| v.to_str().ok()) {
        let id = id.trim();
        if !id.is_empty() {
            return id.to_string();
        }
    }

    format!("req_{}", uuid::Uuid::new_v4().simple())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_model_from_body_before_query() {
        let body = br#"{"model":"gpt-4o"}"#;
        let mut query = HashMap::new();
        query.insert("model".to_string(), "claude-3".to_string());

        let model = extract_model(body, &query);
        assert_eq!(model.as_deref(), Some("gpt-4o"));
    }

    #[test]
    fn extracts_model_from_query_when_body_missing() {
        let body = br#"{"messages":[]}"#;
        let mut query = HashMap::new();
        query.insert("model".to_string(), "claude-3-sonnet".to_string());

        let model = extract_model(body, &query);
        assert_eq!(model.as_deref(), Some("claude-3-sonnet"));
    }

    #[test]
    fn detects_stream_variants() {
        assert!(detect_stream(br#"{"stream":true}"#));
        assert!(detect_stream(br#"{"stream":"true"}"#));
        assert!(detect_stream(br#"{"stream":"TRUE"}"#));
        assert!(!detect_stream(br#"{"stream":false}"#));
        assert!(!detect_stream(br#"{"messages":[]}"#));
    }

    #[test]
    fn maps_target_paths_by_protocol() {
        assert_eq!(
            map_target_path("/v1/chat/completions", Protocol::AnthropicMessages),
            "/v1/messages"
        );
        assert_eq!(
            map_target_path("/v1/chat/completions", Protocol::OpenAIChat),
            "/v1/chat/completions"
        );
    }
}
