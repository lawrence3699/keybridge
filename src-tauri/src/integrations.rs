use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::{Command as StdCommand, Stdio},
};

use chrono::Utc;
use directories::BaseDirs;
use serde_json::{Map, Value};
use tokio::{io::AsyncWriteExt, process::Command};
use toml_edit::{value, DocumentMut};

use crate::{
    credentials,
    error::{KeyBridgeError, Result},
    models::{
        ActionResult, AppConfig, ClaudeRestoreState, IntegrationStatus, ProviderKind,
        ProviderProfile,
    },
    storage::ConfigStore,
};

const CLAUDE_ENV_KEYS: &[&str] = &[
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_CUSTOM_MODEL_OPTION",
    "ANTHROPIC_CUSTOM_MODEL_OPTION_NAME",
    "CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY",
    "CLAUDE_CODE_ATTRIBUTION_HEADER",
    "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS",
];

pub fn detect_all(config: &AppConfig) -> Vec<IntegrationStatus> {
    vec![
        detect_codex(config),
        detect_claude_code(config),
        detect_cursor(config),
    ]
}

fn detect_codex(config: &AppConfig) -> IntegrationStatus {
    let executable = find_executable("codex");
    let (mode, detail) = executable
        .as_ref()
        .and_then(|path| {
            StdCommand::new(path)
                .args(["login", "status"])
                .output()
                .ok()
        })
        .map(|output| {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let lowercase = text.to_lowercase();
            if lowercase.contains("api key") {
                ("api_key".to_string(), "已通过 API Key 登录".to_string())
            } else if lowercase.contains("chatgpt") || lowercase.contains("access token") {
                ("subscription".to_string(), "已通过账号套餐登录".to_string())
            } else if output.status.success() {
                ("connected".to_string(), "Codex 已登录".to_string())
            } else {
                ("signed_out".to_string(), "Codex 尚未登录".to_string())
            }
        })
        .unwrap_or_else(|| ("unavailable".to_string(), "未检测到 Codex CLI".to_string()));

    IntegrationStatus {
        id: "codex".to_string(),
        name: "Codex".to_string(),
        detected: executable.is_some(),
        executable: executable.map(|path| path.display().to_string()),
        mode,
        detail,
        automation_level: "full".to_string(),
        configured_profile_id: config.routes.codex.clone(),
    }
}

fn detect_claude_code(config: &AppConfig) -> IntegrationStatus {
    let executable = find_executable("claude");
    let settings = claude_settings_path();
    let gateway_configured = fs::read_to_string(&settings)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| {
            value
                .get("env")
                .and_then(Value::as_object)
                .and_then(|env| env.get("ANTHROPIC_BASE_URL"))
                .and_then(Value::as_str)
                .map(|url| url.contains("127.0.0.1"))
        })
        .unwrap_or(false);

    IntegrationStatus {
        id: "claude_code".to_string(),
        name: "Claude Code".to_string(),
        detected: executable.is_some(),
        executable: executable.map(|path| path.display().to_string()),
        mode: if gateway_configured {
            "gateway".to_string()
        } else {
            "native".to_string()
        },
        detail: if gateway_configured {
            "已连接 KeyBridge 本地网关".to_string()
        } else if find_executable("claude").is_some() {
            "已安装，可切换为本地网关模式".to_string()
        } else {
            "未检测到 Claude Code CLI".to_string()
        },
        automation_level: "full".to_string(),
        configured_profile_id: config.routes.claude_code.clone(),
    }
}

fn detect_cursor(config: &AppConfig) -> IntegrationStatus {
    let executable = cursor_path();
    IntegrationStatus {
        id: "cursor".to_string(),
        name: "Cursor".to_string(),
        detected: executable.is_some(),
        executable: executable.map(|path| path.display().to_string()),
        mode: if config.routes.cursor.is_some() {
            "assisted".to_string()
        } else {
            "native".to_string()
        },
        detail: if config.routes.cursor.is_some() {
            "已保存目标配置；密钥需在 Cursor 官方设置页确认".to_string()
        } else if cursor_path().is_some() {
            "已安装；Cursor 暂无稳定的外部密钥写入接口".to_string()
        } else {
            "未检测到 Cursor".to_string()
        },
        automation_level: "assisted".to_string(),
        configured_profile_id: config.routes.cursor.clone(),
    }
}

pub async fn configure_codex(
    store: &ConfigStore,
    profile: &ProviderProfile,
) -> Result<ActionResult> {
    if profile.kind == ProviderKind::Anthropic {
        return Err(KeyBridgeError::Message(
            "Codex 当前需要 OpenAI Responses 兼容接口，不能直接使用 Anthropic 原生 Key".to_string(),
        ));
    }

    let codex = find_executable("codex")
        .ok_or_else(|| KeyBridgeError::Message("未检测到 Codex CLI".to_string()))?;
    let secret = credentials::get(&profile.id)?;

    let mut child = Command::new(&codex)
        .args(["login", "--with-api-key"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    if let Some(stdin) = child.stdin.as_mut() {
        stdin.write_all(secret.as_bytes()).await?;
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().await?;
    if !output.status.success() {
        return Err(KeyBridgeError::Message(
            "Codex 拒绝了登录请求，请检查 Key、接口地址或 Codex 版本".to_string(),
        ));
    }

    let (config_path, backup_path) = write_codex_config(profile)?;
    store.update(|config| {
        config.routes.codex = Some(profile.id.clone());
        Ok(())
    })?;

    Ok(ActionResult {
        success: true,
        message: format!("Codex 已切换到 {}", profile.label),
        backup_path: backup_path.map(|path| path.display().to_string()),
        manual_step: Some(format!("配置文件：{}", config_path.display())),
    })
}

pub fn configure_claude_code(
    store: &ConfigStore,
    profile: &ProviderProfile,
) -> Result<ActionResult> {
    let config = store.snapshot();
    let settings_path = claude_settings_path();
    if let Some(parent) = settings_path.parent() {
        fs::create_dir_all(parent)?;
    }

    let backup_path = backup_file(&settings_path)?;
    let mut root = if settings_path.exists() {
        serde_json::from_slice::<Value>(&fs::read(&settings_path)?)?
    } else {
        Value::Object(Map::new())
    };
    if !root.is_object() {
        root = Value::Object(Map::new());
    }

    let root_object = root.as_object_mut().expect("root was normalized to object");
    let env_value = root_object
        .entry("env".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !env_value.is_object() {
        *env_value = Value::Object(Map::new());
    }
    let env_object = env_value
        .as_object_mut()
        .expect("env was normalized to object");
    let restore_env = CLAUDE_ENV_KEYS
        .iter()
        .map(|key| {
            (
                (*key).to_string(),
                env_object
                    .get(*key)
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
            )
        })
        .collect::<BTreeMap<_, _>>();
    env_object.insert(
        "ANTHROPIC_BASE_URL".to_string(),
        Value::String(format!("http://127.0.0.1:{}", config.gateway.port)),
    );
    env_object.insert(
        "ANTHROPIC_AUTH_TOKEN".to_string(),
        Value::String(config.gateway.local_token),
    );
    env_object.insert(
        "ANTHROPIC_MODEL".to_string(),
        Value::String(profile.model.clone()),
    );
    env_object.insert(
        "ANTHROPIC_CUSTOM_MODEL_OPTION".to_string(),
        Value::String(profile.model.clone()),
    );
    env_object.insert(
        "ANTHROPIC_CUSTOM_MODEL_OPTION_NAME".to_string(),
        Value::String(format!("{} via KeyBridge", profile.label)),
    );
    env_object.insert(
        "CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY".to_string(),
        Value::String("1".to_string()),
    );
    env_object.insert(
        "CLAUDE_CODE_ATTRIBUTION_HEADER".to_string(),
        Value::String("0".to_string()),
    );
    env_object.insert(
        "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS".to_string(),
        Value::String("1".to_string()),
    );
    env_object.remove("ANTHROPIC_API_KEY");
    fs::write(&settings_path, serde_json::to_vec_pretty(&root)?)?;

    store.update(|config| {
        config.routes.claude_code = Some(profile.id.clone());
        if config.claude_restore.is_none() {
            config.claude_restore = Some(ClaudeRestoreState {
                env: restore_env,
                captured_at: Utc::now(),
            });
        }
        Ok(())
    })?;

    Ok(ActionResult {
        success: true,
        message: format!("Claude Code 已连接到 {}", profile.label),
        backup_path: backup_path.map(|path| path.display().to_string()),
        manual_step: Some("重新启动 Claude Code 后生效".to_string()),
    })
}

pub fn restore_claude_subscription(store: &ConfigStore) -> Result<ActionResult> {
    let config = store.snapshot();
    let settings_path = claude_settings_path();
    if !settings_path.exists() {
        store.update(|config| {
            config.routes.claude_code = None;
            config.claude_restore = None;
            Ok(())
        })?;
        return Ok(ActionResult {
            success: true,
            message: "Claude Code 已恢复账号套餐模式".to_string(),
            backup_path: None,
            manual_step: Some("重新启动 Claude Code 后生效".to_string()),
        });
    }

    let backup_path = backup_file(&settings_path)?;
    let mut root = serde_json::from_slice::<Value>(&fs::read(&settings_path)?)?;
    if let Some(root_object) = root.as_object_mut() {
        if let Some(env_object) = root_object.get_mut("env").and_then(Value::as_object_mut) {
            if let Some(restore) = config.claude_restore.as_ref() {
                for key in CLAUDE_ENV_KEYS {
                    match restore.env.get(*key).and_then(Clone::clone) {
                        Some(value) => {
                            env_object.insert((*key).to_string(), Value::String(value));
                        }
                        None => {
                            env_object.remove(*key);
                        }
                    }
                }
            } else {
                if env_object.get("ANTHROPIC_BASE_URL").and_then(Value::as_str)
                    == Some(format!("http://127.0.0.1:{}", config.gateway.port).as_str())
                {
                    for key in CLAUDE_ENV_KEYS {
                        if *key != "ANTHROPIC_API_KEY" {
                            env_object.remove(*key);
                        }
                    }
                }
            }
            if env_object.is_empty() {
                root_object.remove("env");
            }
        }
    }
    fs::write(&settings_path, serde_json::to_vec_pretty(&root)?)?;
    store.update(|config| {
        config.routes.claude_code = None;
        config.claude_restore = None;
        Ok(())
    })?;

    Ok(ActionResult {
        success: true,
        message: "Claude Code 已恢复账号套餐模式".to_string(),
        backup_path: backup_path.map(|path| path.display().to_string()),
        manual_step: Some("无需退出账号；重新启动 Claude Code 后生效".to_string()),
    })
}

pub fn configure_cursor(store: &ConfigStore, profile: &ProviderProfile) -> Result<ActionResult> {
    store.update(|config| {
        config.routes.cursor = Some(profile.id.clone());
        Ok(())
    })?;

    Ok(ActionResult {
        success: true,
        message: format!("已为 Cursor 选中 {}", profile.label),
        backup_path: None,
        manual_step: Some(
            "KeyBridge 不会修改 Cursor 的内部加密数据库。请打开 Cursor → Settings → Models，粘贴密钥并启用对应模型。"
                .to_string(),
        ),
    })
}

pub fn launch_codex_account_login() -> Result<ActionResult> {
    let codex = find_executable("codex")
        .ok_or_else(|| KeyBridgeError::Message("未检测到 Codex CLI".to_string()))?;

    #[cfg(target_os = "macos")]
    {
        let command = format!("'{}' logout; '{}' login", codex.display(), codex.display());
        let script = format!(
            "tell application \"Terminal\" to do script {}",
            apple_script_string(&command)
        );
        StdCommand::new("osascript").args(["-e", &script]).spawn()?;
    }

    #[cfg(target_os = "windows")]
    {
        let command = format!(
            "\"{}\" logout && \"{}\" login",
            codex.display(),
            codex.display()
        );
        StdCommand::new("cmd")
            .args(["/C", "start", "", "cmd", "/K", &command])
            .spawn()?;
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        StdCommand::new(codex).arg("login").spawn()?;
    }

    Ok(ActionResult {
        success: true,
        message: "已打开 Codex 官方账号登录流程".to_string(),
        backup_path: None,
        manual_step: Some("请在新终端窗口中完成浏览器登录".to_string()),
    })
}

pub fn open_cursor_settings() -> Result<ActionResult> {
    #[cfg(target_os = "macos")]
    StdCommand::new("open").args(["-a", "Cursor"]).spawn()?;

    #[cfg(target_os = "windows")]
    StdCommand::new("cmd")
        .args(["/C", "start", "", "cursor://settings/models"])
        .spawn()?;

    Ok(ActionResult {
        success: true,
        message: "已打开 Cursor".to_string(),
        backup_path: None,
        manual_step: Some("进入 Settings → Models → API Keys".to_string()),
    })
}

fn write_codex_config(profile: &ProviderProfile) -> Result<(PathBuf, Option<PathBuf>)> {
    let base_dirs =
        BaseDirs::new().ok_or_else(|| KeyBridgeError::Message("无法确定用户目录".to_string()))?;
    let codex_home = env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| base_dirs.home_dir().join(".codex"));
    fs::create_dir_all(&codex_home)?;
    let path = codex_home.join("config.toml");
    let backup = backup_file(&path)?;
    let source = fs::read_to_string(&path).unwrap_or_default();
    let mut document = source.parse::<DocumentMut>().unwrap_or_default();
    document["model"] = value(profile.model.clone());
    document["model_provider"] = value("openai");
    document["openai_base_url"] = value(profile.base_url.trim_end_matches('/'));
    document["cli_auth_credentials_store"] = value("keyring");
    fs::write(&path, document.to_string())?;
    Ok((path, backup))
}

fn backup_file(path: &Path) -> Result<Option<PathBuf>> {
    if !path.exists() {
        return Ok(None);
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let filename = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("config");
    let backup_dir = parent.join("keybridge-backups");
    fs::create_dir_all(&backup_dir)?;
    let backup = backup_dir.join(format!(
        "{}-{}.bak",
        filename,
        Utc::now().format("%Y%m%d-%H%M%S")
    ));
    fs::copy(path, &backup)?;
    Ok(Some(backup))
}

fn claude_settings_path() -> PathBuf {
    BaseDirs::new()
        .map(|base| base.home_dir().join(".claude").join("settings.json"))
        .unwrap_or_else(|| PathBuf::from(".claude/settings.json"))
}

fn find_executable(name: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = env::var_os("PATH") {
        for directory in env::split_paths(&path) {
            candidates.push(directory.join(name));
            #[cfg(target_os = "windows")]
            candidates.push(directory.join(format!("{name}.exe")));
            #[cfg(target_os = "windows")]
            candidates.push(directory.join(format!("{name}.cmd")));
        }
    }

    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from(format!("/opt/homebrew/bin/{name}")));
        candidates.push(PathBuf::from(format!("/usr/local/bin/{name}")));
    }

    candidates.into_iter().find(|path| path.is_file())
}

fn cursor_path() -> Option<PathBuf> {
    if let Some(path) = find_executable("cursor") {
        return Some(path);
    }

    #[cfg(target_os = "macos")]
    {
        let path = PathBuf::from("/Applications/Cursor.app");
        if path.exists() {
            return Some(path);
        }
    }

    #[cfg(target_os = "windows")]
    if let Some(base) = BaseDirs::new() {
        let path = base
            .data_local_dir()
            .join("Programs")
            .join("cursor")
            .join("Cursor.exe");
        if path.exists() {
            return Some(path);
        }
    }

    None
}

#[cfg(target_os = "macos")]
fn apple_script_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}
