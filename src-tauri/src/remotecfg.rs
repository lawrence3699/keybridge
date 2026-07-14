use std::{fs, path::PathBuf, time::Duration};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::error::{KeyBridgeError, Result};

/// Baked-in defaults; the remote config overrides them without an app release.
pub const DEFAULT_RELAY_BASE_URL: &str = "https://quota-cpa.codeprism.tech";
pub const REMOTE_CONFIG_URL: &str = "https://cpa.codeprism.tech/keybridge/config.json";

/// A remote (or cached) config may only point the relay at these hosts — a
/// compromised config server must not be able to redirect the stored key to
/// an arbitrary endpoint. The user's manual override is exempt.
const ALLOWED_RELAY_SUFFIXES: &[&str] = &[".codeprism.tech"];

fn relay_host_allowed(url: &str) -> bool {
    match reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_owned))
    {
        Some(host) => ALLOWED_RELAY_SUFFIXES
            .iter()
            .any(|suffix| host == suffix.trim_start_matches('.') || host.ends_with(suffix)),
        None => false,
    }
}

const DEFAULT_CODEX_MODEL: &str = "gpt-5.6-sol";
const DEFAULT_OPUS_MODEL: &str = "claude-opus-4-8";
const DEFAULT_SONNET_MODEL: &str = "claude-sonnet-4-5-20250929";
const DEFAULT_HAIKU_MODEL: &str = "claude-haiku-4-5-20251001";
const MAX_REMOTE_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoteConfig {
    /// Host root, no trailing slash, no /v1 (Claude Code style).
    pub relay_base_url: String,
    pub codex_model: String,
    pub claude_opus_model: String,
    pub claude_sonnet_model: String,
    pub claude_haiku_model: String,
    pub min_app_version: Option<String>,
    pub notice: Option<String>,
}

impl Default for RemoteConfig {
    fn default() -> Self {
        Self {
            relay_base_url: DEFAULT_RELAY_BASE_URL.to_string(),
            codex_model: DEFAULT_CODEX_MODEL.to_string(),
            claude_opus_model: DEFAULT_OPUS_MODEL.to_string(),
            claude_sonnet_model: DEFAULT_SONNET_MODEL.to_string(),
            claude_haiku_model: DEFAULT_HAIKU_MODEL.to_string(),
            min_app_version: None,
            notice: None,
        }
    }
}

impl RemoteConfig {
    fn sanitized(mut self) -> Self {
        self.relay_base_url = normalize_base_url(&self.relay_base_url);
        if self.relay_base_url.is_empty()
            || !self.relay_base_url.starts_with("https://")
            || !relay_host_allowed(&self.relay_base_url)
        {
            self.relay_base_url = DEFAULT_RELAY_BASE_URL.to_string();
        }
        if self.codex_model.trim().is_empty() {
            self.codex_model = DEFAULT_CODEX_MODEL.to_string();
        }
        if self.claude_opus_model.trim().is_empty() {
            self.claude_opus_model = DEFAULT_OPUS_MODEL.to_string();
        }
        if self.claude_sonnet_model.trim().is_empty() {
            self.claude_sonnet_model = DEFAULT_SONNET_MODEL.to_string();
        }
        if self.claude_haiku_model.trim().is_empty() {
            self.claude_haiku_model = DEFAULT_HAIKU_MODEL.to_string();
        }
        self
    }
}

/// Strip trailing slashes and a trailing /v1 so the stored value is always
/// the host root; writers add /v1 where a tool needs it.
pub fn normalize_base_url(url: &str) -> String {
    let mut base = url.trim().trim_end_matches('/').to_string();
    if base.ends_with("/v1") {
        base.truncate(base.len() - 3);
        base = base.trim_end_matches('/').to_string();
    }
    base
}

fn cache_path() -> Option<PathBuf> {
    ProjectDirs::from("io", "KeyBridge", "KeyBridge")
        .map(|dirs| dirs.config_dir().join("remote_config.json"))
}

fn override_path() -> Option<PathBuf> {
    ProjectDirs::from("io", "KeyBridge", "KeyBridge")
        .map(|dirs| dirs.config_dir().join("relay_override.txt"))
}

/// User-set relay address; takes precedence over remote and baked-in values.
pub fn load_override() -> Option<String> {
    let path = override_path()?;
    let text = fs::read_to_string(path).ok()?;
    let base = normalize_base_url(&text);
    (!base.is_empty() && base.starts_with("https://")).then_some(base)
}

pub fn set_override(url: Option<&str>) -> Result<()> {
    let path = override_path()
        .ok_or_else(|| KeyBridgeError::Message("无法确定应用数据目录".to_string()))?;
    match url.map(normalize_base_url).filter(|base| !base.is_empty()) {
        Some(base) => {
            if !base.starts_with("https://") {
                return Err(KeyBridgeError::Message(
                    "地址必须以 https:// 开头".to_string(),
                ));
            }
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, base)?;
        }
        None => {
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

fn load_cache() -> Option<RemoteConfig> {
    let path = cache_path()?;
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice::<RemoteConfig>(&bytes)
        .ok()
        .map(RemoteConfig::sanitized)
}

fn store_cache(config: &RemoteConfig) {
    if let Some(path) = cache_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(config) {
            let _ = fs::write(path, bytes);
        }
    }
}

async fn fetch_remote() -> Result<RemoteConfig> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()?;
    let mut response = client.get(REMOTE_CONFIG_URL).send().await?;
    if !response.status().is_success() {
        return Err(KeyBridgeError::Message(format!(
            "remote config HTTP {}",
            response.status()
        )));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_REMOTE_BYTES as u64)
    {
        return Err(KeyBridgeError::Message(
            "remote config too large".to_string(),
        ));
    }
    // Read in chunks with a running cap rather than buffering an
    // arbitrarily large body first.
    let mut bytes: Vec<u8> = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > MAX_REMOTE_BYTES {
            return Err(KeyBridgeError::Message(
                "remote config too large".to_string(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice::<RemoteConfig>(&bytes)?.sanitized())
}

/// Remote first, cached copy second, baked-in defaults last; a user override
/// of the relay address wins over all of them. Never fails.
pub async fn effective_config() -> RemoteConfig {
    let mut config = match fetch_remote().await {
        Ok(config) => {
            store_cache(&config);
            config
        }
        Err(_) => load_cache().unwrap_or_default(),
    };
    if let Some(base) = load_override() {
        config.relay_base_url = base;
    }
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_strips_v1_and_slashes() {
        assert_eq!(
            normalize_base_url("https://relay.example.com/v1/"),
            "https://relay.example.com"
        );
        assert_eq!(
            normalize_base_url("https://relay.example.com"),
            "https://relay.example.com"
        );
        assert_eq!(
            normalize_base_url("https://relay.example.com///"),
            "https://relay.example.com"
        );
    }

    #[test]
    fn sanitize_rejects_http_and_empty() {
        let config = RemoteConfig {
            relay_base_url: "http://evil.example.com".to_string(),
            ..RemoteConfig::default()
        }
        .sanitized();
        assert_eq!(config.relay_base_url, DEFAULT_RELAY_BASE_URL);

        let config = RemoteConfig {
            relay_base_url: "  ".to_string(),
            codex_model: "".to_string(),
            ..RemoteConfig::default()
        }
        .sanitized();
        assert_eq!(config.relay_base_url, DEFAULT_RELAY_BASE_URL);
        assert_eq!(config.codex_model, DEFAULT_CODEX_MODEL);
    }
}
