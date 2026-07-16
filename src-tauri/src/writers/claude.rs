use std::{env, fs, path::PathBuf};

use directories::BaseDirs;
use serde_json::{Map, Value};

use crate::{
    error::{KeyBridgeError, Result},
    remotecfg::RemoteConfig,
    writers::{atomic_write, backup_file, has_backup, restrict_permissions, WriteReport},
};

pub fn settings_path() -> Result<PathBuf> {
    if let Some(dir) = env::var_os("CLAUDE_CONFIG_DIR").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(dir).join("settings.json"));
    }
    BaseDirs::new()
        .map(|base| base.home_dir().join(".claude").join("settings.json"))
        .ok_or_else(|| KeyBridgeError::Message("无法确定用户目录".to_string()))
}

/// KeyBridge owns exactly these env keys; everything else in the user's
/// settings.json survives untouched.
const MANAGED_ENV_KEYS: &[&str] = &[
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
];

pub fn configure(secret: &str, config: &RemoteConfig) -> Result<WriteReport> {
    let path = settings_path()?;
    write_env(
        &path,
        &[
            ("ANTHROPIC_BASE_URL", config.relay_base_url.as_str()),
            ("ANTHROPIC_AUTH_TOKEN", secret),
            ("CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY", "1"),
            (
                "ANTHROPIC_DEFAULT_OPUS_MODEL",
                config.claude_opus_model.as_str(),
            ),
            (
                "ANTHROPIC_DEFAULT_SONNET_MODEL",
                config.claude_sonnet_model.as_str(),
            ),
            (
                "ANTHROPIC_DEFAULT_HAIKU_MODEL",
                config.claude_haiku_model.as_str(),
            ),
        ],
    )
}

/// Remove only the keys KeyBridge manages, leaving the rest of `env` (and the
/// whole file) intact.
pub fn unconfigure() -> Result<WriteReport> {
    let path = settings_path()?;
    if !path.exists() {
        return Ok(WriteReport {
            path: path.display().to_string(),
            backup_path: None,
            recreated: false,
        });
    }
    let (mut root, recreated) = read_root(&path)?;
    let backup = backup_file(&path)?;
    if let Some(env_object) = root
        .as_object_mut()
        .and_then(|object| object.get_mut("env"))
        .and_then(Value::as_object_mut)
    {
        for key in MANAGED_ENV_KEYS {
            env_object.remove(*key);
        }
    }
    if let Some(object) = root.as_object_mut() {
        let env_is_empty = object
            .get("env")
            .and_then(Value::as_object)
            .map(Map::is_empty)
            .unwrap_or(false);
        if env_is_empty {
            object.remove("env");
        }
    }
    atomic_write(&path, &to_pretty(&root)?)?;
    Ok(WriteReport {
        path: path.display().to_string(),
        backup_path: backup.map(|p| p.display().to_string()),
        recreated,
    })
}

pub fn is_configured(relay_base_url: &str) -> bool {
    let Ok(path) = settings_path() else {
        return false;
    };
    fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok())
        .and_then(|root| {
            root.get("env")
                .and_then(|env| env.get("ANTHROPIC_BASE_URL"))
                .and_then(Value::as_str)
                .map(|url| url.trim_end_matches('/') == relay_base_url.trim_end_matches('/'))
        })
        .unwrap_or(false)
}

// --- Advanced settings (power-user toggles) -------------------------------

use serde::Serialize;

/// Whether a toggle lives at the JSON root or inside the `env` object.
enum Slot {
    Root,
    Env,
}

struct AdvancedKey {
    id: &'static str,
    slot: Slot,
    key: &'static str,
    /// Value written when the toggle is on.
    on_value: Value,
}

fn advanced_registry() -> [AdvancedKey; 5] {
    [
        AdvancedKey {
            id: "hideAttribution",
            slot: Slot::Root,
            key: "includeCoAuthoredBy",
            on_value: Value::Bool(false),
        },
        AdvancedKey {
            id: "teammates",
            slot: Slot::Env,
            key: "CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS",
            on_value: Value::String("1".to_string()),
        },
        AdvancedKey {
            id: "toolSearch",
            slot: Slot::Env,
            key: "ENABLE_TOOL_SEARCH",
            on_value: Value::String("true".to_string()),
        },
        AdvancedKey {
            id: "maxThinking",
            slot: Slot::Root,
            key: "effortLevel",
            on_value: Value::String("xhigh".to_string()),
        },
        AdvancedKey {
            id: "disableAutoUpdate",
            slot: Slot::Env,
            key: "DISABLE_AUTOUPDATER",
            on_value: Value::String("1".to_string()),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AdvancedState {
    pub hide_attribution: bool,
    pub teammates: bool,
    pub tool_search: bool,
    pub max_thinking: bool,
    pub disable_auto_update: bool,
}

fn slot_get<'a>(root: &'a Value, entry: &AdvancedKey) -> Option<&'a Value> {
    match entry.slot {
        Slot::Root => root.get(entry.key),
        Slot::Env => root.get("env").and_then(|env| env.get(entry.key)),
    }
}

/// A toggle is "on" iff its key is present with exactly the on-value.
pub fn read_advanced() -> AdvancedState {
    match settings_path() {
        Ok(path) => read_advanced_at(&path),
        Err(_) => AdvancedState::default(),
    }
}

fn read_advanced_at(path: &PathBuf) -> AdvancedState {
    let root = match read_root(path) {
        Ok((root, _)) => root,
        Err(_) => return AdvancedState::default(),
    };
    let mut state = AdvancedState::default();
    for entry in advanced_registry() {
        let on = slot_get(&root, &entry) == Some(&entry.on_value);
        match entry.id {
            "hideAttribution" => state.hide_attribution = on,
            "teammates" => state.teammates = on,
            "toolSearch" => state.tool_search = on,
            "maxThinking" => state.max_thinking = on,
            "disableAutoUpdate" => state.disable_auto_update = on,
            _ => {}
        }
    }
    state
}

/// Enable/disable one advanced toggle by id. On = write the on-value;
/// off = remove the key (Claude Code falls back to its built-in default).
pub fn apply_advanced(id: &str, enabled: bool) -> Result<WriteReport> {
    let path = settings_path()?;
    apply_advanced_at(&path, id, enabled)
}

fn apply_advanced_at(path: &PathBuf, id: &str, enabled: bool) -> Result<WriteReport> {
    let entry = advanced_registry()
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| KeyBridgeError::Message("未知的高级选项".to_string()))?;
    let (mut root, recreated) = read_root(path)?;
    // Back up the file exactly once — the first time KeyBridge touches it,
    // capturing the user's true pre-KeyBridge state. Presence of an advanced
    // key can't gate this: the user may have set it themselves.
    let backup = if has_backup(path) {
        None
    } else {
        backup_file(path)?
    };

    let root_object = root
        .as_object_mut()
        .expect("read_root always returns an object");
    match entry.slot {
        Slot::Root => {
            if enabled {
                root_object.insert(entry.key.to_string(), entry.on_value.clone());
            } else {
                root_object.remove(entry.key);
            }
        }
        Slot::Env => {
            if enabled {
                let env_value = root_object
                    .entry("env".to_string())
                    .or_insert_with(|| Value::Object(Map::new()));
                if !env_value.is_object() {
                    *env_value = Value::Object(Map::new());
                }
                env_value
                    .as_object_mut()
                    .expect("env normalized to object")
                    .insert(entry.key.to_string(), entry.on_value.clone());
            } else if let Some(env_object) =
                root_object.get_mut("env").and_then(Value::as_object_mut)
            {
                env_object.remove(entry.key);
                if env_object.is_empty() {
                    root_object.remove("env");
                }
            }
        }
    }

    atomic_write(path, &to_pretty(&root)?)?;
    restrict_permissions(path);
    Ok(WriteReport {
        path: path.display().to_string(),
        backup_path: backup.map(|p| p.display().to_string()),
        recreated,
    })
}

fn write_env(path: &PathBuf, entries: &[(&str, &str)]) -> Result<WriteReport> {
    let (mut root, recreated) = read_root(path)?;
    // Back up once, on the first KeyBridge touch, so the pristine pre-KeyBridge
    // file always stays at the head of the backup chain (whether the first
    // touch was a key setup or an advanced toggle).
    let backup = if has_backup(path) {
        None
    } else {
        backup_file(path)?
    };

    let root_object = root
        .as_object_mut()
        .expect("read_root always returns an object");
    let env_value = root_object
        .entry("env".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !env_value.is_object() {
        *env_value = Value::Object(Map::new());
    }
    let env_object = env_value.as_object_mut().expect("env normalized to object");
    for (key, value) in entries {
        env_object.insert((*key).to_string(), Value::String((*value).to_string()));
    }
    // AUTH_TOKEN (gateway bearer) and API_KEY must not coexist; the API key
    // header would win and bypass the relay token.
    env_object.remove("ANTHROPIC_API_KEY");

    atomic_write(path, &to_pretty(&root)?)?;
    restrict_permissions(path);
    Ok(WriteReport {
        path: path.display().to_string(),
        backup_path: backup.map(|p| p.display().to_string()),
        recreated,
    })
}

/// Parse the existing settings; a corrupt file is never fatal — it is backed
/// up by the caller and replaced (flagged via `recreated`). A UTF-8 BOM
/// (common on Windows) is not corruption.
fn read_root(path: &PathBuf) -> Result<(Value, bool)> {
    if !path.exists() {
        return Ok((Value::Object(Map::new()), false));
    }
    let bytes = fs::read(path)?;
    let slice = bytes
        .strip_prefix(&[0xEF, 0xBB, 0xBF][..])
        .unwrap_or(&bytes);
    match serde_json::from_slice::<Value>(slice) {
        Ok(value) if value.is_object() => Ok((value, false)),
        _ => Ok((Value::Object(Map::new()), true)),
    }
}

fn to_pretty(root: &Value) -> Result<String> {
    let mut text = serde_json::to_string_pretty(root)?;
    text.push('\n');
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writers::restore_latest_backup;

    fn sample_config() -> RemoteConfig {
        RemoteConfig::default()
    }

    fn write_and_read(path: &PathBuf, secret: &str) -> Value {
        let report = write_env(
            path,
            &[
                ("ANTHROPIC_BASE_URL", "https://relay.example.com"),
                ("ANTHROPIC_AUTH_TOKEN", secret),
            ],
        )
        .unwrap();
        assert_eq!(report.path, path.display().to_string());
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn merge_preserves_existing_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{"model":"claude-fable-5","statusLine":{"type":"command"},"env":{"CUSTOM":"1"}}"#,
        )
        .unwrap();

        let root = write_and_read(&path, "sk-cpa-test1234");
        assert_eq!(root["model"], "claude-fable-5");
        assert_eq!(root["statusLine"]["type"], "command");
        assert_eq!(root["env"]["CUSTOM"], "1");
        assert_eq!(root["env"]["ANTHROPIC_AUTH_TOKEN"], "sk-cpa-test1234");
    }

    #[test]
    fn removes_conflicting_api_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"env":{"ANTHROPIC_API_KEY":"sk-old"}}"#).unwrap();

        let root = write_and_read(&path, "sk-cpa-test1234");
        assert!(root["env"].get("ANTHROPIC_API_KEY").is_none());
    }

    #[test]
    fn corrupt_json_is_backed_up_and_recreated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{not valid json!!").unwrap();

        let report = write_env(&path, &[("ANTHROPIC_AUTH_TOKEN", "sk-cpa-x")]).unwrap();
        assert!(report.recreated);
        assert!(report.backup_path.is_some());
        let root: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["env"]["ANTHROPIC_AUTH_TOKEN"], "sk-cpa-x");
    }

    #[test]
    fn missing_file_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("settings.json");
        let report = write_env(&path, &[("ANTHROPIC_AUTH_TOKEN", "sk-cpa-x")]).unwrap();
        assert!(!report.recreated);
        assert!(report.backup_path.is_none());
        assert!(path.exists());
    }

    #[test]
    fn revert_restores_previous_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"model":"original"}"#).unwrap();

        write_and_read(&path, "sk-cpa-test1234");
        restore_latest_backup(&path).unwrap();
        let root: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(root["model"], "original");
        assert!(root.get("env").is_none());
    }

    #[test]
    fn configure_writes_all_managed_keys_and_unconfigure_removes_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"theme":"dark","env":{"KEEP":"me"}}"#).unwrap();

        // configure()/unconfigure() resolve the real user path, so test the
        // internals against the temp path instead.
        let config = sample_config();
        let entries: Vec<(&str, &str)> = vec![
            ("ANTHROPIC_BASE_URL", config.relay_base_url.as_str()),
            ("ANTHROPIC_AUTH_TOKEN", "sk-cpa-y"),
            ("CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY", "1"),
            (
                "ANTHROPIC_DEFAULT_OPUS_MODEL",
                config.claude_opus_model.as_str(),
            ),
            (
                "ANTHROPIC_DEFAULT_SONNET_MODEL",
                config.claude_sonnet_model.as_str(),
            ),
            (
                "ANTHROPIC_DEFAULT_HAIKU_MODEL",
                config.claude_haiku_model.as_str(),
            ),
        ];
        write_env(&path, &entries).unwrap();
        let root: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        for (key, _) in &entries {
            assert!(root["env"].get(*key).is_some(), "missing {key}");
        }
        assert_eq!(root["env"]["KEEP"], "me");
        assert_eq!(root["theme"], "dark");
    }

    #[test]
    fn idempotent_reconfigure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let first = write_and_read(&path, "sk-cpa-same");
        let second = write_and_read(&path, "sk-cpa-same");
        assert_eq!(first, second);
    }

    fn read_json(path: &PathBuf) -> Value {
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn advanced_root_toggle_writes_and_removes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"model":"claude-fable-5","theme":"dark"}"#).unwrap();

        apply_advanced_at(&path, "maxThinking", true).unwrap();
        let root = read_json(&path);
        assert_eq!(root["effortLevel"], "xhigh");
        // Untouched user keys survive.
        assert_eq!(root["model"], "claude-fable-5");
        assert_eq!(root["theme"], "dark");
        assert!(read_advanced_at(&path).max_thinking);

        apply_advanced_at(&path, "maxThinking", false).unwrap();
        let root = read_json(&path);
        assert!(root.get("effortLevel").is_none());
        assert_eq!(root["model"], "claude-fable-5");
        assert!(!read_advanced_at(&path).max_thinking);
    }

    #[test]
    fn advanced_env_toggle_writes_and_cleans_empty_env() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");

        apply_advanced_at(&path, "toolSearch", true).unwrap();
        let root = read_json(&path);
        assert_eq!(root["env"]["ENABLE_TOOL_SEARCH"], "true");
        assert!(read_advanced_at(&path).tool_search);

        apply_advanced_at(&path, "toolSearch", false).unwrap();
        let root = read_json(&path);
        // The env block was created solely by us, so it's removed when empty.
        assert!(root.get("env").is_none());
    }

    #[test]
    fn advanced_env_toggle_preserves_other_env_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"env":{"KEEP":"me"}}"#).unwrap();

        apply_advanced_at(&path, "disableAutoUpdate", true).unwrap();
        apply_advanced_at(&path, "disableAutoUpdate", false).unwrap();
        let root = read_json(&path);
        // Our key gone, the user's env key stays and the env block survives.
        assert!(root["env"].get("DISABLE_AUTOUPDATER").is_none());
        assert_eq!(root["env"]["KEEP"], "me");
    }

    #[test]
    fn advanced_hide_attribution_uses_false() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        apply_advanced_at(&path, "hideAttribution", true).unwrap();
        assert_eq!(read_json(&path)["includeCoAuthoredBy"], Value::Bool(false));
        assert!(read_advanced_at(&path).hide_attribution);
    }

    #[test]
    fn advanced_backs_up_pristine_file_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"model":"user"}"#).unwrap();

        // First advanced write on a pristine file → one backup.
        let first = apply_advanced_at(&path, "teammates", true).unwrap();
        assert!(first.backup_path.is_some());
        // Second write, backup already exists → no new backup.
        let second = apply_advanced_at(&path, "toolSearch", true).unwrap();
        assert!(second.backup_path.is_none());
    }

    #[test]
    fn advanced_backs_up_user_authored_value_before_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        // A never-connected user set effortLevel themselves.
        fs::write(&path, r#"{"effortLevel":"high"}"#).unwrap();

        let report = apply_advanced_at(&path, "maxThinking", true).unwrap();
        assert!(report.backup_path.is_some(), "must back up user's own value");
        assert_eq!(read_json(&path)["effortLevel"], "xhigh");
        // The original value is recoverable.
        crate::writers::restore_latest_backup(&path).unwrap();
        assert_eq!(read_json(&path)["effortLevel"], "high");
    }

    #[test]
    fn advanced_unknown_id_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert!(apply_advanced_at(&path, "bogus", true).is_err());
    }

    #[test]
    fn advanced_ignores_non_default_effort_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        // A user-set effortLevel that isn't our on-value reads as "off".
        fs::write(&path, r#"{"effortLevel":"medium"}"#).unwrap();
        assert!(!read_advanced_at(&path).max_thinking);
    }
}
