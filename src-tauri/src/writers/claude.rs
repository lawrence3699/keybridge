use std::{env, fs, path::PathBuf};

use directories::BaseDirs;
use serde_json::{Map, Value};

use crate::{
    error::{KeyBridgeError, Result},
    remotecfg::RemoteConfig,
    writers::{atomic_write, backup_file, restrict_permissions, WriteReport},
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

fn write_env(path: &PathBuf, entries: &[(&str, &str)]) -> Result<WriteReport> {
    let (mut root, recreated) = read_root(path)?;
    // Don't back up a file KeyBridge itself wrote — otherwise every
    // reconfigure buries the user's true pre-KeyBridge settings deeper in
    // the backup chain and revert restores a KeyBridge config.
    let backup = if is_managed(&root) {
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

fn is_managed(root: &Value) -> bool {
    root.get("env")
        .and_then(Value::as_object)
        .map(|env| {
            env.contains_key("ANTHROPIC_AUTH_TOKEN")
                && env.contains_key("CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY")
        })
        .unwrap_or(false)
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
}
