use serde::Serialize;

use crate::{
    credentials,
    error::{KeyBridgeError, Result},
    keyparse::{self, KeyExtraction},
    remotecfg::{self, RemoteConfig},
    tools::{self, ToolStatus},
    validate::{self, ValidateResult},
    writers::{
        self,
        claude::{self, AdvancedState},
        codex, WriteReport,
    },
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSnapshot {
    pub config: RemoteConfig,
    pub key_hint: Option<String>,
    pub tools: Vec<ToolStatus>,
    pub app_version: String,
    pub relay_overridden: bool,
    pub advanced: AdvancedState,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupReport {
    pub claude: WriteReport,
    pub codex: WriteReport,
    pub validation: Option<ValidateResult>,
}

#[tauri::command]
pub fn parse_key(text: String) -> KeyExtraction {
    keyparse::extract_key(&text)
}

#[tauri::command]
pub async fn get_snapshot(app: tauri::AppHandle) -> Result<AppSnapshot> {
    let config = remotecfg::effective_config().await;
    let key_hint = credentials::get()?.map(|secret| credentials::key_hint(&secret));
    Ok(AppSnapshot {
        tools: tool_statuses(&config),
        config,
        key_hint,
        app_version: app.package_info().version.to_string(),
        relay_overridden: remotecfg::load_override().is_some(),
        advanced: claude::read_advanced(),
    })
}

/// Toggle one advanced power-user setting. The five toggles all write Claude
/// Code's settings.json; two of them mirror onto Codex. Returns the fresh
/// state so the UI can render without a full snapshot refetch.
#[tauri::command]
pub fn set_advanced(id: String, enabled: bool) -> Result<AdvancedState> {
    claude::apply_advanced(&id, enabled)?;
    let mirror = match id.as_str() {
        "maxThinking" => Some(codex::set_reasoning_effort(enabled)),
        "disableAutoUpdate" => Some(codex::set_auto_update_disabled(enabled)),
        _ => None,
    };
    // Keep the two tools consistent: if the Codex mirror fails, roll the
    // Claude write back so on-disk state matches the UI's rollback.
    if let Some(Err(error)) = mirror {
        let _ = claude::apply_advanced(&id, !enabled);
        return Err(error);
    }
    Ok(claude::read_advanced())
}

/// Set (or clear, with None/empty) a manual relay address, then re-apply the
/// tool configs if a key is already stored.
#[tauri::command]
pub async fn set_relay_override(url: Option<String>) -> Result<()> {
    remotecfg::set_override(url.as_deref().filter(|value| !value.trim().is_empty()))?;
    if let Some(secret) = credentials::get()? {
        let config = remotecfg::effective_config().await;
        claude::configure(&secret, &config)?;
        codex::configure(&secret, &config)?;
    }
    Ok(())
}

/// The one-click flow: keychain → Claude Code → Codex → best-effort validate.
#[tauri::command]
pub async fn setup_tools(key: String) -> Result<SetupReport> {
    let key = key.trim().to_string();
    if key.is_empty() {
        return Err(KeyBridgeError::Message("未识别到 Key".to_string()));
    }
    let config = remotecfg::effective_config().await;

    credentials::set(&key)?;
    let claude_report = claude::configure(&key, &config)?;
    let codex_report = codex::configure(&key, &config)?;
    let validation = validate::validate_key(&key, &config.relay_base_url)
        .await
        .ok();

    Ok(SetupReport {
        claude: claude_report,
        codex: codex_report,
        validation,
    })
}

#[tauri::command]
pub async fn validate_current_key() -> Result<ValidateResult> {
    let secret =
        credentials::get()?.ok_or_else(|| KeyBridgeError::Message("尚未保存 Key".to_string()))?;
    let config = remotecfg::effective_config().await;
    validate::validate_key(&secret, &config.relay_base_url).await
}

/// Restore the pre-KeyBridge backup; on a fresh install (no backup exists)
/// fall back to surgically stripping the KeyBridge-managed entries.
#[tauri::command]
pub fn revert_tool(tool: String) -> Result<String> {
    let path = match tool.as_str() {
        "claude" => claude::settings_path()?,
        "codex" => codex::config_path()?,
        _ => return Err(KeyBridgeError::Message("未知工具".to_string())),
    };
    match writers::restore_latest_backup(&path) {
        Ok(restored) => Ok(restored.display().to_string()),
        Err(_) => {
            match tool.as_str() {
                "claude" => claude::unconfigure()?,
                _ => codex::unconfigure()?,
            };
            // The only backup now on disk is the token-bearing snapshot
            // unconfigure just took of a KeyBridge-managed file; drop it.
            writers::purge_backups(&path);
            Ok(path.display().to_string())
        }
    }
}

/// Wipe the stored key, strip KeyBridge-managed entries from both tools, and
/// purge token-bearing backups.
#[tauri::command]
pub fn remove_key() -> Result<()> {
    credentials::delete()?;
    claude::unconfigure()?;
    codex::unconfigure()?;
    if let Ok(path) = claude::settings_path() {
        writers::purge_backups(&path);
    }
    if let Ok(path) = codex::config_path() {
        writers::purge_backups(&path);
    }
    Ok(())
}

fn tool_statuses(config: &RemoteConfig) -> Vec<ToolStatus> {
    let claude_path = claude::settings_path().ok();
    let codex_path = codex::config_path().ok();
    vec![
        ToolStatus {
            id: "claude".to_string(),
            installed: tools::find_executable("claude").is_some(),
            configured: claude::is_configured(&config.relay_base_url),
            has_backup: claude_path
                .as_deref()
                .map(writers::has_backup)
                .unwrap_or(false),
            config_path: claude_path
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
        },
        ToolStatus {
            id: "codex".to_string(),
            installed: tools::find_executable("codex").is_some(),
            configured: codex::is_configured(),
            has_backup: codex_path
                .as_deref()
                .map(writers::has_backup)
                .unwrap_or(false),
            config_path: codex_path
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
        },
    ]
}
