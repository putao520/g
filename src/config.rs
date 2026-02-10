use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use llm_converter::protocol::Protocol;
use serde::Deserialize;

use crate::error::GatewayError;

const DEFAULT_CONFIG_RELATIVE: &str = ".g/config.yaml";

#[derive(Debug, Clone, Deserialize)]
pub struct GatewayConfig {
    pub models: Vec<ModelRoute>,
    #[serde(default)]
    pub gateway: GatewaySettings,
    pub default: Option<DefaultRoute>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelRoute {
    pub pattern: String,
    pub vendor: String,
    pub base_url: String,
    pub protocol: Protocol,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    pub model_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DefaultRoute {
    pub vendor: String,
    pub base_url: String,
    pub protocol: Protocol,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    pub model_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GatewaySettings {
    #[serde(default = "default_listen_addr")]
    pub listen_addr: String,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    #[serde(default = "default_log_format")]
    pub log_format: String,
    #[serde(default = "default_timeout")]
    pub upstream_timeout_secs: u64,
    #[serde(default = "default_max_retries")]
    pub upstream_max_retries: u32,
    #[serde(default = "default_retry_backoff_ms")]
    pub retry_backoff_ms: u64,
}

#[derive(Debug, Clone)]
pub struct SelectedRoute {
    pub vendor: String,
    pub base_url: String,
    pub protocol: Protocol,
    pub api_key: Option<String>,
    pub mapped_model_name: Option<String>,
}

fn default_listen_addr() -> String {
    "0.0.0.0:8080".to_string()
}

fn default_log_level() -> String {
    "info".to_string()
}

fn default_log_format() -> String {
    "pretty".to_string()
}

fn default_timeout() -> u64 {
    60
}

fn default_max_retries() -> u32 {
    2
}

fn default_retry_backoff_ms() -> u64 {
    300
}

impl Default for GatewaySettings {
    fn default() -> Self {
        Self {
            listen_addr: default_listen_addr(),
            log_level: default_log_level(),
            log_format: default_log_format(),
            upstream_timeout_secs: default_timeout(),
            upstream_max_retries: default_max_retries(),
            retry_backoff_ms: default_retry_backoff_ms(),
        }
    }
}

impl GatewayConfig {
    pub fn load() -> Result<Self, GatewayError> {
        let path = resolve_config_path();
        Self::load_from_path(path)
    }

    pub fn load_from_path(path: impl AsRef<Path>) -> Result<Self, GatewayError> {
        let raw = fs::read_to_string(path.as_ref())
            .map_err(|e| GatewayError::Config(format!("{}", e)))?;
        let cfg: Self =
            serde_yaml::from_str(&raw).map_err(|e| GatewayError::Config(format!("{}", e)))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn select_route(&self, model: Option<&str>) -> Result<SelectedRoute, GatewayError> {
        if let Some(model_name) = model {
            for route in &self.models {
                if pattern_match(&route.pattern, model_name) {
                    return Ok(SelectedRoute {
                        vendor: route.vendor.clone(),
                        base_url: route.base_url.clone(),
                        protocol: route.protocol,
                        api_key: resolve_api_key(
                            route.api_key.as_ref(),
                            route.api_key_env.as_ref(),
                        )?,
                        mapped_model_name: route.model_name.clone(),
                    });
                }
            }
            if let Some(default) = &self.default {
                return Ok(SelectedRoute {
                    vendor: default.vendor.clone(),
                    base_url: default.base_url.clone(),
                    protocol: default.protocol,
                    api_key: resolve_api_key(
                        default.api_key.as_ref(),
                        default.api_key_env.as_ref(),
                    )?,
                    mapped_model_name: default.model_name.clone(),
                });
            }
            return Err(GatewayError::ModelNotFound(model_name.to_string()));
        }

        if let Some(default) = &self.default {
            return Ok(SelectedRoute {
                vendor: default.vendor.clone(),
                base_url: default.base_url.clone(),
                protocol: default.protocol,
                api_key: resolve_api_key(default.api_key.as_ref(), default.api_key_env.as_ref())?,
                mapped_model_name: default.model_name.clone(),
            });
        }

        Err(GatewayError::ModelNotFound("<missing model>".to_string()))
    }

    fn validate(&self) -> Result<(), GatewayError> {
        for route in &self.models {
            validate_api_key(route.api_key.as_ref(), route.api_key_env.as_ref())?;
        }
        if let Some(default) = &self.default {
            validate_api_key(default.api_key.as_ref(), default.api_key_env.as_ref())?;
        }
        Ok(())
    }
}

fn validate_api_key(
    api_key: Option<&String>,
    api_key_env: Option<&String>,
) -> Result<(), GatewayError> {
    if api_key.is_none() && api_key_env.is_none() {
        return Err(GatewayError::Config(
            "api_key or api_key_env must be configured".to_string(),
        ));
    }
    Ok(())
}

fn resolve_api_key(
    api_key: Option<&String>,
    api_key_env: Option<&String>,
) -> Result<Option<String>, GatewayError> {
    if let Some(key) = api_key {
        return Ok(Some(key.clone()));
    }
    if let Some(var_name) = api_key_env {
        let val = env::var(var_name)
            .map_err(|_| GatewayError::Config(format!("missing env var {}", var_name)))?;
        if val.trim().is_empty() {
            return Err(GatewayError::Config(format!("empty env var {}", var_name)));
        }
        return Ok(Some(val));
    }
    Ok(None)
}

pub fn pattern_match(pattern: &str, model: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return model.starts_with(prefix);
    }
    pattern == model
}

fn resolve_config_path() -> PathBuf {
    if let Ok(path) = env::var("G_CONFIG_PATH") {
        if !path.trim().is_empty() {
            return PathBuf::from(path);
        }
    }

    if let Ok(home) = env::var("HOME") {
        return PathBuf::from(home).join(DEFAULT_CONFIG_RELATIVE);
    }

    PathBuf::from(DEFAULT_CONFIG_RELATIVE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pattern_match() {
        assert!(pattern_match("gpt-*", "gpt-4"));
        assert!(pattern_match("*", "anything"));
        assert!(pattern_match("gpt-4", "gpt-4"));
        assert!(!pattern_match("gpt-4", "gpt-4o"));
    }
}
