use std::time::Instant;

use chrono::Utc;
use tauri::{AppHandle, State};
use tauri_plugin_clipboard_manager::ClipboardExt;

use crate::{
    credentials,
    error::{KeyBridgeError, Result},
    integrations,
    models::{
        ActionResult, ConfigureIntegrationInput, DashboardState, ProfileInput, ProviderKind,
        ProviderProfile, ValidationResult, ValidationSnapshot,
    },
    AppState,
};

#[tauri::command]
pub async fn get_dashboard(state: State<'_, AppState>) -> Result<DashboardState> {
    let config = state.store.snapshot();
    let integrations = integrations::detect_all(&config);
    let gateway = state.gateway.status().await;
    Ok(DashboardState {
        profiles: config.profiles,
        integrations,
        gateway,
        config_path: state.store.path().display().to_string(),
    })
}

#[tauri::command]
pub fn save_profile(input: ProfileInput, state: State<'_, AppState>) -> Result<ProviderProfile> {
    let label = input.label.trim();
    let model = input.model.trim();
    if label.is_empty() || model.is_empty() {
        return Err(KeyBridgeError::Message(
            "配置名称和模型名称不能为空".to_string(),
        ));
    }

    let id = input.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let existing = state
        .store
        .snapshot()
        .profiles
        .into_iter()
        .find(|profile| profile.id == id);
    let secret = input.api_key.map(|key| key.trim().to_string());
    if existing.is_none() && secret.as_deref().unwrap_or_default().is_empty() {
        return Err(KeyBridgeError::Message(
            "新配置必须提供 API Key".to_string(),
        ));
    }
    if let Some(secret) = secret.as_ref().filter(|key| !key.is_empty()) {
        credentials::set(&id, secret)?;
    }

    let now = Utc::now();
    let base_url = input
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| input.kind.default_base_url())
        .trim_end_matches('/')
        .to_string();
    let profile = ProviderProfile {
        id: id.clone(),
        label: label.to_string(),
        kind: input.kind,
        base_url,
        model: model.to_string(),
        key_hint: secret
            .as_deref()
            .filter(|key| !key.is_empty())
            .map(credentials::key_hint)
            .or_else(|| existing.as_ref().map(|profile| profile.key_hint.clone()))
            .unwrap_or_else(|| "••••••••".to_string()),
        created_at: existing
            .as_ref()
            .map(|profile| profile.created_at)
            .unwrap_or(now),
        updated_at: now,
        last_validation: existing.and_then(|profile| profile.last_validation),
    };

    state.store.update(|config| {
        if let Some(index) = config.profiles.iter().position(|item| item.id == id) {
            config.profiles[index] = profile.clone();
        } else {
            config.profiles.push(profile.clone());
        }
        Ok(())
    })?;
    Ok(profile)
}

#[tauri::command]
pub fn delete_profile(profile_id: String, state: State<'_, AppState>) -> Result<ActionResult> {
    credentials::delete(&profile_id)?;
    state.store.update(|config| {
        config.profiles.retain(|profile| profile.id != profile_id);
        if config.routes.codex.as_deref() == Some(&profile_id) {
            config.routes.codex = None;
        }
        if config.routes.claude_code.as_deref() == Some(&profile_id) {
            config.routes.claude_code = None;
        }
        if config.routes.cursor.as_deref() == Some(&profile_id) {
            config.routes.cursor = None;
        }
        Ok(())
    })?;
    Ok(ActionResult {
        success: true,
        message: "配置与系统钥匙串中的密钥已删除".to_string(),
        backup_path: None,
        manual_step: None,
    })
}

#[tauri::command]
pub async fn validate_profile(
    profile_id: String,
    state: State<'_, AppState>,
) -> Result<ValidationResult> {
    let profile = find_profile(&state, &profile_id)?;
    let secret = credentials::get(&profile.id)?;
    let start = Instant::now();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let request = match profile.kind {
        ProviderKind::Anthropic => client
            .get(join_endpoint(&profile.base_url, "/v1/models"))
            .header("x-api-key", secret)
            .header("anthropic-version", "2023-06-01"),
        ProviderKind::OpenAi | ProviderKind::OpenAiCompatible => client
            .get(join_endpoint(&profile.base_url, "/models"))
            .bearer_auth(secret),
    };
    let response = request.send().await?;
    let latency_ms = start.elapsed().as_millis() as u64;
    let ok = response.status().is_success();
    let message = if ok {
        "连接成功，API Key 可用".to_string()
    } else {
        format!(
            "接口返回 HTTP {}，请检查 Key、地址和权限",
            response.status()
        )
    };
    let snapshot = ValidationSnapshot {
        ok,
        message: message.clone(),
        checked_at: Utc::now(),
        latency_ms: Some(latency_ms),
    };
    state.store.update(|config| {
        if let Some(item) = config
            .profiles
            .iter_mut()
            .find(|item| item.id == profile_id)
        {
            item.last_validation = Some(snapshot);
            item.updated_at = Utc::now();
        }
        Ok(())
    })?;
    Ok(ValidationResult {
        ok,
        message,
        latency_ms,
    })
}

#[tauri::command]
pub async fn configure_integration(
    input: ConfigureIntegrationInput,
    state: State<'_, AppState>,
) -> Result<ActionResult> {
    let profile = find_profile(&state, &input.profile_id)?;
    match input.integration_id.as_str() {
        "codex" => integrations::configure_codex(&state.store, &profile).await,
        "claude_code" => integrations::configure_claude_code(&state.store, &profile),
        "cursor" => integrations::configure_cursor(&state.store, &profile),
        _ => Err(KeyBridgeError::Message("未知的软件适配器".to_string())),
    }
}

#[tauri::command]
pub async fn start_gateway(state: State<'_, AppState>) -> Result<crate::models::GatewayStatus> {
    state.gateway.start().await
}

#[tauri::command]
pub async fn stop_gateway(state: State<'_, AppState>) -> Result<crate::models::GatewayStatus> {
    Ok(state.gateway.stop().await)
}

#[tauri::command]
pub fn launch_codex_account_login() -> Result<ActionResult> {
    integrations::launch_codex_account_login()
}

#[tauri::command]
pub fn restore_claude_subscription(state: State<'_, AppState>) -> Result<ActionResult> {
    integrations::restore_claude_subscription(&state.store)
}

#[tauri::command]
pub fn open_cursor_settings() -> Result<ActionResult> {
    integrations::open_cursor_settings()
}

#[tauri::command]
pub fn copy_profile_key(
    profile_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ActionResult> {
    let _ = find_profile(&state, &profile_id)?;
    let secret = credentials::get(&profile_id)?;
    app.clipboard()
        .write_text(secret)
        .map_err(|error| KeyBridgeError::Message(format!("无法写入系统剪贴板：{error}")))?;
    Ok(ActionResult {
        success: true,
        message: "API Key 已复制；粘贴后请及时清空剪贴板".to_string(),
        backup_path: None,
        manual_step: Some("剪贴板可能被其他本地程序读取，请仅在需要时使用".to_string()),
    })
}

fn find_profile(state: &State<'_, AppState>, profile_id: &str) -> Result<ProviderProfile> {
    state
        .store
        .snapshot()
        .profiles
        .into_iter()
        .find(|profile| profile.id == profile_id)
        .ok_or_else(|| KeyBridgeError::Message("API 配置不存在".to_string()))
}

fn join_endpoint(base_url: &str, path: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if base.ends_with("/v1") && path.starts_with("/v1/") {
        format!("{}{}", base, &path[3..])
    } else {
        format!("{base}{path}")
    }
}
