use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use llm_converter::Protocol;
use serde::{Deserialize, Serialize};

use crate::error::GatewayError;

const DEFAULT_CONFIG_PATH: &str = "~/.g/config.yaml";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GatewayConfig {
    pub models: Vec<ModelRoute>,
    #[serde(default)]
    pub gateway: GatewaySettings,
    #[serde(default)]
    pub default: Option<DefaultRoute>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ModelRoute {
    pub pattern: String,
    pub vendor: String,
    pub base_url: String,
    #[serde(deserialize_with = "deserialize_protocol")]
    pub protocol: Protocol,
    pub api_key_env: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DefaultRoute {
    pub vendor: String,
    pub base_url: String,
    #[serde(deserialize_with = "deserialize_protocol")]
    pub protocol: Protocol,
    pub api_key_env: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedRoute {
    pub pattern: String,
    pub vendor: String,
    pub base_url: String,
    pub protocol: Protocol,
    pub api_key_env: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GatewaySettings {
    #[serde(default = "default_listen_addr")]
    pub listen_addr: String,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    #[serde(default = "default_log_format")]
    pub log_format: String,
    #[serde(default = "default_timeout_secs")]
    pub upstream_timeout_secs: u64,
    #[serde(default = "default_max_retries")]
    pub upstream_max_retries: u32,
    #[serde(default = "default_retry_backoff_ms")]
    pub retry_backoff_ms: u64,
}

impl Default for GatewaySettings {
    fn default() -> Self {
        Self {
            listen_addr: default_listen_addr(),
            log_level: default_log_level(),
            log_format: default_log_format(),
            upstream_timeout_secs: default_timeout_secs(),
            upstream_max_retries: default_max_retries(),
            retry_backoff_ms: default_retry_backoff_ms(),
        }
    }
}

impl GatewayConfig {
    pub fn load() -> Result<Self, GatewayError> {
        let path = config_path();
        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: impl AsRef<Path>) -> Result<Self, GatewayError> {
        let path_ref = path.as_ref();
        let raw = fs::read_to_string(path_ref).map_err(|err| {
            GatewayError::config(
                format!("failed to read config {}: {err}", path_ref.display()),
                None,
            )
        })?;

        let cfg: GatewayConfig = serde_yaml::from_str(&raw)
            .map_err(|err| GatewayError::config(format!("invalid yaml: {err}"), None))?;

        cfg.validate()?;
        Ok(cfg)
    }

    pub fn resolve_route(&self, model: &str) -> Option<ResolvedRoute> {
        for route in &self.models {
            if pattern_matches(&route.pattern, model) {
                return Some(ResolvedRoute {
                    pattern: route.pattern.clone(),
                    vendor: route.vendor.clone(),
                    base_url: route.base_url.clone(),
                    protocol: route.protocol,
                    api_key_env: route.api_key_env.clone(),
                });
            }
        }

        self.default.as_ref().map(|d| ResolvedRoute {
            pattern: "<default>".to_string(),
            vendor: d.vendor.clone(),
            base_url: d.base_url.clone(),
            protocol: d.protocol,
            api_key_env: d.api_key_env.clone(),
        })
    }

    pub fn patterns(&self) -> Vec<String> {
        self.models.iter().map(|m| m.pattern.clone()).collect()
    }

    fn validate(&self) -> Result<(), GatewayError> {
        if self.models.is_empty() && self.default.is_none() {
            return Err(GatewayError::config(
                "config must contain at least one models entry or a default route",
                None,
            ));
        }

        for route in &self.models {
            validate_route_fields(
                &route.pattern,
                &route.vendor,
                &route.base_url,
                &route.api_key_env,
            )?;
        }

        if let Some(d) = &self.default {
            validate_route_fields("*", &d.vendor, &d.base_url, &d.api_key_env)?;
        }

        Ok(())
    }
}

fn validate_route_fields(
    pattern: &str,
    vendor: &str,
    base_url: &str,
    api_key_env: &str,
) -> Result<(), GatewayError> {
    if pattern.trim().is_empty() {
        return Err(GatewayError::config("route pattern cannot be empty", None));
    }
    if vendor.trim().is_empty() {
        return Err(GatewayError::config("route vendor cannot be empty", None));
    }
    if base_url.trim().is_empty() {
        return Err(GatewayError::config("route base_url cannot be empty", None));
    }
    if api_key_env.trim().is_empty() {
        return Err(GatewayError::config(
            "route api_key_env cannot be empty",
            None,
        ));
    }
    Ok(())
}

pub fn pattern_matches(pattern: &str, model: &str) -> bool {
    if pattern == "*" {
        return true;
    }

    if let Some(prefix) = pattern.strip_suffix('*') {
        return model.starts_with(prefix);
    }

    pattern == model
}

fn config_path() -> PathBuf {
    if let Ok(path) = env::var("G_CONFIG_PATH") {
        return PathBuf::from(path);
    }

    expand_tilde(DEFAULT_CONFIG_PATH)
}

fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Ok(home) = env::var("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

fn deserialize_protocol<'de, D>(deserializer: D) -> Result<Protocol, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let mut raw = String::deserialize(deserializer)?;
    raw.make_ascii_lowercase();

    if raw == "stable_diffusion" {
        raw = "stablediffusion".to_string();
    }

    raw.parse::<Protocol>().map_err(serde::de::Error::custom)
}

fn default_listen_addr() -> String {
    "0.0.0.0:8080".to_string()
}

fn default_log_level() -> String {
    "info".to_string()
}

fn default_log_format() -> String {
    "json".to_string()
}

fn default_timeout_secs() -> u64 {
    60
}

fn default_max_retries() -> u32 {
    2
}

fn default_retry_backoff_ms() -> u64 {
    300
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_exact_prefix_and_global_patterns() {
        assert!(pattern_matches("gpt-4", "gpt-4"));
        assert!(!pattern_matches("gpt-4", "gpt-4o"));
        assert!(pattern_matches("gpt-*", "gpt-4o"));
        assert!(pattern_matches("*", "anything"));
    }

    #[test]
    fn resolves_first_matching_route() {
        let cfg = GatewayConfig {
            models: vec![
                ModelRoute {
                    pattern: "gpt-*".to_string(),
                    vendor: "openai".to_string(),
                    base_url: "https://api.openai.com".to_string(),
                    protocol: Protocol::OpenAIChat,
                    api_key_env: "OPENAI_API_KEY".to_string(),
                },
                ModelRoute {
                    pattern: "*".to_string(),
                    vendor: "fallback".to_string(),
                    base_url: "https://x.example".to_string(),
                    protocol: Protocol::AnthropicMessages,
                    api_key_env: "FALLBACK_KEY".to_string(),
                },
            ],
            gateway: GatewaySettings::default(),
            default: None,
        };

        let route = cfg.resolve_route("gpt-4o").expect("route");
        assert_eq!(route.vendor, "openai");
        assert_eq!(route.protocol, Protocol::OpenAIChat);
    }

    #[test]
    fn supports_protocol_alias_stable_diffusion() {
        #[derive(Deserialize)]
        struct Wrapper {
            #[serde(deserialize_with = "deserialize_protocol")]
            protocol: Protocol,
        }

        let cfg: Wrapper = serde_yaml::from_str("protocol: stable_diffusion").expect("yaml");
        assert_eq!(cfg.protocol, Protocol::StableDiffusion);
    }
}
