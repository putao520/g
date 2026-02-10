use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::{Value, json};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum GatewayError {
    #[error("{message}")]
    Config {
        message: String,
        details: Option<Value>,
        request_id: Option<String>,
    },
    #[error("{message}")]
    ModelNotFound {
        message: String,
        details: Option<Value>,
        request_id: Option<String>,
    },
    #[error("{message}")]
    Protocol {
        message: String,
        details: Option<Value>,
        request_id: Option<String>,
    },
    #[error("{message}")]
    ProtocolNotFound {
        message: String,
        details: Option<Value>,
        request_id: Option<String>,
    },
    #[error("{message}")]
    Upstream {
        message: String,
        status: StatusCode,
        details: Option<Value>,
        request_id: Option<String>,
    },
    #[error("{message}")]
    Timeout {
        message: String,
        details: Option<Value>,
        request_id: Option<String>,
    },
    #[error("{message}")]
    RateLimit {
        message: String,
        details: Option<Value>,
        request_id: Option<String>,
    },
}

#[derive(Debug, Serialize)]
struct ErrorPayload {
    error: ErrorBody,
    request_id: String,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    code: &'static str,
    message: String,
    #[serde(rename = "type")]
    typ: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Value>,
}

impl GatewayError {
    pub fn config(message: impl Into<String>, details: Option<Value>) -> Self {
        Self::Config {
            message: message.into(),
            details,
            request_id: None,
        }
    }

    pub fn model_not_found(
        model: impl Into<String>,
        available_patterns: Vec<String>,
        request_id: String,
    ) -> Self {
        let model = model.into();
        Self::ModelNotFound {
            message: format!("No matching configuration found for model: {model}"),
            details: Some(json!({
                "model": model,
                "available_patterns": available_patterns
            })),
            request_id: Some(request_id),
        }
    }

    pub fn protocol(message: impl Into<String>, request_id: String) -> Self {
        Self::Protocol {
            message: message.into(),
            details: None,
            request_id: Some(request_id),
        }
    }

    pub fn protocol_not_found(message: impl Into<String>, request_id: String) -> Self {
        Self::ProtocolNotFound {
            message: message.into(),
            details: None,
            request_id: Some(request_id),
        }
    }

    pub fn upstream(message: impl Into<String>, status: StatusCode, request_id: String) -> Self {
        Self::Upstream {
            message: message.into(),
            status,
            details: None,
            request_id: Some(request_id),
        }
    }

    pub fn timeout(message: impl Into<String>, request_id: String) -> Self {
        Self::Timeout {
            message: message.into(),
            details: None,
            request_id: Some(request_id),
        }
    }

    pub fn rate_limit(message: impl Into<String>, request_id: String) -> Self {
        Self::RateLimit {
            message: message.into(),
            details: None,
            request_id: Some(request_id),
        }
    }

    pub fn with_request_id(self, request_id: impl Into<String>) -> Self {
        let request_id = Some(request_id.into());
        match self {
            Self::Config {
                message, details, ..
            } => Self::Config {
                message,
                details,
                request_id,
            },
            Self::ModelNotFound {
                message, details, ..
            } => Self::ModelNotFound {
                message,
                details,
                request_id,
            },
            Self::Protocol {
                message, details, ..
            } => Self::Protocol {
                message,
                details,
                request_id,
            },
            Self::ProtocolNotFound {
                message, details, ..
            } => Self::ProtocolNotFound {
                message,
                details,
                request_id,
            },
            Self::Upstream {
                message,
                status,
                details,
                ..
            } => Self::Upstream {
                message,
                status,
                details,
                request_id,
            },
            Self::Timeout {
                message, details, ..
            } => Self::Timeout {
                message,
                details,
                request_id,
            },
            Self::RateLimit {
                message, details, ..
            } => Self::RateLimit {
                message,
                details,
                request_id,
            },
        }
    }

    fn code(&self) -> &'static str {
        match self {
            Self::Config { .. } => "CONFIG_ERROR",
            Self::ModelNotFound { .. } => "MODEL_NOT_FOUND",
            Self::Protocol { .. } | Self::ProtocolNotFound { .. } => "PROTOCOL_ERROR",
            Self::Upstream { .. } => "UPSTREAM_ERROR",
            Self::Timeout { .. } => "TIMEOUT_ERROR",
            Self::RateLimit { .. } => "RATE_LIMIT_ERROR",
        }
    }

    fn typ(&self) -> &'static str {
        match self {
            Self::Config { .. } => "config_error",
            Self::ModelNotFound { .. } => "routing_error",
            Self::Protocol { .. } | Self::ProtocolNotFound { .. } => "protocol_error",
            Self::Upstream { .. } => "network_error",
            Self::Timeout { .. } => "network_error",
            Self::RateLimit { .. } => "network_error",
        }
    }

    fn status(&self) -> StatusCode {
        match self {
            Self::Config { .. } => StatusCode::INTERNAL_SERVER_ERROR,
            Self::ModelNotFound { .. } => StatusCode::NOT_FOUND,
            Self::Protocol { .. } => StatusCode::BAD_REQUEST,
            Self::ProtocolNotFound { .. } => StatusCode::NOT_FOUND,
            Self::Upstream { status, .. } => *status,
            Self::Timeout { .. } => StatusCode::GATEWAY_TIMEOUT,
            Self::RateLimit { .. } => StatusCode::TOO_MANY_REQUESTS,
        }
    }

    fn message(&self) -> &str {
        match self {
            Self::Config { message, .. }
            | Self::ModelNotFound { message, .. }
            | Self::Protocol { message, .. }
            | Self::ProtocolNotFound { message, .. }
            | Self::Upstream { message, .. }
            | Self::Timeout { message, .. }
            | Self::RateLimit { message, .. } => message,
        }
    }

    fn details(&self) -> Option<&Value> {
        match self {
            Self::Config { details, .. }
            | Self::ModelNotFound { details, .. }
            | Self::Protocol { details, .. }
            | Self::ProtocolNotFound { details, .. }
            | Self::Upstream { details, .. }
            | Self::Timeout { details, .. }
            | Self::RateLimit { details, .. } => details.as_ref(),
        }
    }

    fn request_id(&self) -> Option<&str> {
        match self {
            Self::Config { request_id, .. }
            | Self::ModelNotFound { request_id, .. }
            | Self::Protocol { request_id, .. }
            | Self::ProtocolNotFound { request_id, .. }
            | Self::Upstream { request_id, .. }
            | Self::Timeout { request_id, .. }
            | Self::RateLimit { request_id, .. } => request_id.as_deref(),
        }
    }
}

impl IntoResponse for GatewayError {
    fn into_response(self) -> Response {
        let status = self.status();
        let payload = ErrorPayload {
            error: ErrorBody {
                code: self.code(),
                message: self.message().to_string(),
                typ: self.typ(),
                details: self.details().cloned(),
            },
            request_id: self
                .request_id()
                .map(str::to_string)
                .unwrap_or_else(|| "req_unknown".to_string()),
        };
        (status, Json(payload)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    #[tokio::test]
    async fn error_response_contains_required_fields() {
        let err = GatewayError::protocol("unsupported path", "req_123".to_string());
        let resp = err.into_response();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        let body = to_bytes(resp.into_body(), usize::MAX).await.expect("bytes");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("json");

        assert_eq!(value["error"]["code"], "PROTOCOL_ERROR");
        assert_eq!(value["error"]["type"], "protocol_error");
        assert_eq!(value["request_id"], "req_123");
    }
}
