use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    #[error("failed to load config: {0}")]
    Config(String),
    #[error("route not found for model: {0}")]
    ModelNotFound(String),
    #[error("unsupported path: {0}")]
    UnsupportedPath(String),
    #[error("protocol conversion failed: {0}")]
    Protocol(String),
    #[error("upstream request failed: {0}")]
    Upstream(String),
    #[error("upstream timeout")]
    Timeout,
    #[error("invalid request: {0}")]
    BadRequest(String),
}

#[derive(Debug, Serialize)]
pub struct ErrorEnvelope {
    pub error: ErrorBody,
    pub request_id: String,
}

#[derive(Debug, Serialize)]
pub struct ErrorBody {
    pub code: &'static str,
    pub message: String,
    #[serde(rename = "type")]
    pub typ: &'static str,
}

impl GatewayError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Config(_) => "CONFIG_ERROR",
            Self::ModelNotFound(_) => "MODEL_NOT_FOUND",
            Self::UnsupportedPath(_) => "PROTOCOL_ERROR",
            Self::Protocol(_) => "PROTOCOL_ERROR",
            Self::Upstream(_) => "UPSTREAM_ERROR",
            Self::Timeout => "TIMEOUT_ERROR",
            Self::BadRequest(_) => "PROTOCOL_ERROR",
        }
    }

    pub fn typ(&self) -> &'static str {
        match self {
            Self::Config(_) => "config_error",
            Self::ModelNotFound(_) => "routing_error",
            Self::UnsupportedPath(_) => "protocol_error",
            Self::Protocol(_) => "protocol_error",
            Self::Upstream(_) => "network_error",
            Self::Timeout => "network_error",
            Self::BadRequest(_) => "request_error",
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Self::Config(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Self::ModelNotFound(_) => StatusCode::NOT_FOUND,
            Self::UnsupportedPath(_) => StatusCode::NOT_FOUND,
            Self::Protocol(_) | Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Upstream(_) => StatusCode::BAD_GATEWAY,
            Self::Timeout => StatusCode::GATEWAY_TIMEOUT,
        }
    }

    pub fn into_response_with_id(self, request_id: String) -> Response {
        let status = self.status();
        let body = ErrorEnvelope {
            error: ErrorBody {
                code: self.code(),
                message: self.to_string(),
                typ: self.typ(),
            },
            request_id,
        };
        (status, Json(body)).into_response()
    }
}
