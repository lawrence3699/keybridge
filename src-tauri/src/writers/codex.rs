use std::{env, fs, path::PathBuf};

use directories::BaseDirs;
use toml_edit::{table, value, DocumentMut, Item};

use crate::{
    error::{KeyBridgeError, Result},
    remotecfg::RemoteConfig,
    writers::{atomic_write, backup_file, has_backup, restrict_permissions, WriteReport},
};

const PROVIDER_ID: &str = "keybridge";

pub fn config_path() -> Result<PathBuf> {
    let home = env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| BaseDirs::new().map(|base| base.home_dir().join(".codex")))
        .ok_or_else(|| KeyBridgeError::Message("无法确定用户目录".to_string()))?;
    Ok(home.join("config.toml"))
}

/// Relay mode: point Codex at the KeyBridge relay.
pub fn configure(secret: &str, config: &RemoteConfig) -> Result<WriteReport> {
    let path = config_path()?;
    write_provider(
        &path,
        secret,
        &config.relay_base_url,
        &config.codex_model,
        "KeyBridge",
    )
}

/// Third-party mode: point Codex at an arbitrary OpenAI-compatible provider.
/// `base_host_root` has no `/v1` (added here); `name` is cosmetic.
pub fn configure_provider(
    secret: &str,
    base_host_root: &str,
    model: &str,
    name: &str,
) -> Result<WriteReport> {
    let path = config_path()?;
    write_provider(&path, secret, base_host_root, model, name)
}

/// Read back the base URL KeyBridge wrote for Codex, as host-root (no `/v1`),
/// so validation and the snapshot know which endpoint is active.
pub fn configured_base_url() -> Option<String> {
    let path = config_path().ok()?;
    let text = fs::read_to_string(&path).ok()?;
    let document = text.trim_start_matches('\u{feff}').parse::<DocumentMut>().ok()?;
    let base = document
        .get("model_providers")
        .and_then(Item::as_table)
        .and_then(|providers| providers.get(PROVIDER_ID))
        .and_then(Item::as_table)
        .and_then(|provider| provider.get("base_url"))
        .and_then(Item::as_str)?;
    Some(crate::remotecfg::normalize_base_url(base))
}

/// Point Codex back to its built-in provider and drop the
/// [model_providers.keybridge] table; everything else is preserved.
pub fn unconfigure() -> Result<WriteReport> {
    let path = config_path()?;
    if !path.exists() {
        return Ok(WriteReport {
            path: path.display().to_string(),
            backup_path: None,
            recreated: false,
        });
    }
    let (mut document, recreated) = read_document(&path)?;
    let backup = backup_file(&path)?;
    let is_ours = document
        .get("model_provider")
        .and_then(Item::as_str)
        .map(|provider| provider == PROVIDER_ID)
        .unwrap_or(false);
    if is_ours {
        document.remove("model_provider");
        document.remove("model");
    }
    if let Some(providers) = document
        .get_mut("model_providers")
        .and_then(Item::as_table_mut)
    {
        providers.remove(PROVIDER_ID);
    }
    atomic_write(&path, &document.to_string())?;
    Ok(WriteReport {
        path: path.display().to_string(),
        backup_path: backup.map(|p| p.display().to_string()),
        recreated,
    })
}

/// Mirror of Claude Code's "max effort" toggle onto Codex.
pub fn set_reasoning_effort(enabled: bool) -> Result<WriteReport> {
    let path = config_path()?;
    set_root_key(
        &path,
        "model_reasoning_effort",
        enabled.then(|| value("xhigh")),
    )
}

/// Mirror of "disable auto-update": Codex only checks on startup, so setting
/// `check_for_update_on_startup = false` is the equivalent.
pub fn set_auto_update_disabled(disabled: bool) -> Result<WriteReport> {
    let path = config_path()?;
    set_root_key(
        &path,
        "check_for_update_on_startup",
        disabled.then(|| value(false)),
    )
}

/// Set (Some) or remove (None) a top-level key, preserving everything else.
/// Backs up once, on the first KeyBridge touch, capturing the user's own
/// pre-KeyBridge config (which may already contain a user-set value).
fn set_root_key(
    path: &PathBuf,
    key: &str,
    new_value: Option<toml_edit::Item>,
) -> Result<WriteReport> {
    // Removing a key from a file that doesn't exist is a no-op — don't
    // conjure ~/.codex/config.toml just to strip a key that isn't there.
    if new_value.is_none() && !path.exists() {
        return Ok(WriteReport {
            path: path.display().to_string(),
            backup_path: None,
            recreated: false,
        });
    }
    let (mut document, recreated) = read_document(path)?;
    let backup = if has_backup(path) {
        None
    } else {
        backup_file(path)?
    };
    match new_value {
        Some(item) => document[key] = item,
        None => {
            document.remove(key);
        }
    }
    atomic_write(path, &document.to_string())?;
    restrict_permissions(path);
    Ok(WriteReport {
        path: path.display().to_string(),
        backup_path: backup.map(|p| p.display().to_string()),
        recreated,
    })
}

pub fn is_configured() -> bool {
    let Ok(path) = config_path() else {
        return false;
    };
    fs::read_to_string(&path)
        .ok()
        .and_then(|text| {
            text.trim_start_matches('\u{feff}')
                .parse::<DocumentMut>()
                .ok()
        })
        .and_then(|document| {
            document
                .get("model_provider")
                .and_then(Item::as_str)
                .map(|provider| provider == PROVIDER_ID)
        })
        .unwrap_or(false)
}

fn write_provider(
    path: &PathBuf,
    secret: &str,
    base_host_root: &str,
    model: &str,
    name: &str,
) -> Result<WriteReport> {
    let (mut document, recreated) = read_document(path)?;
    // Back up once, on the first KeyBridge touch, so the pristine pre-KeyBridge
    // config stays at the head of the backup chain and revert restores it.
    let backup = if has_backup(path) {
        None
    } else {
        backup_file(path)?
    };

    document["model"] = value(model);
    document["model_provider"] = value(PROVIDER_ID);
    // Clean up a stray root-level key written by earlier builds.
    document.remove("supports_websockets");

    if document.get("model_providers").is_none() {
        document["model_providers"] = table();
    }
    let providers = document["model_providers"].as_table_mut().ok_or_else(|| {
        KeyBridgeError::Message("config.toml 中 model_providers 不是表".to_string())
    })?;
    providers.set_implicit(true);
    if providers.get(PROVIDER_ID).is_none() {
        providers.insert(PROVIDER_ID, table());
    }
    let provider = providers[PROVIDER_ID]
        .as_table_mut()
        .ok_or_else(|| KeyBridgeError::Message("provider 条目格式异常".to_string()))?;
    provider["name"] = value(name);
    provider["base_url"] = value(format!("{}/v1", base_host_root.trim_end_matches('/')));
    provider["wire_api"] = value("responses");
    // The relay's upstream pool has websockets disabled.
    provider["supports_websockets"] = value(false);
    // Must stay false/absent: true forces Codex's ChatGPT login screen even
    // though the bearer below already authenticates against the relay.
    provider.remove("requires_openai_auth");
    provider["experimental_bearer_token"] = value(secret);

    atomic_write(path, &document.to_string())?;
    restrict_permissions(path);
    Ok(WriteReport {
        path: path.display().to_string(),
        backup_path: backup.map(|p| p.display().to_string()),
        recreated,
    })
}

/// A corrupt config.toml is backed up by the caller and rebuilt from scratch
/// rather than crashing the flow. A UTF-8 BOM is not corruption.
fn read_document(path: &PathBuf) -> Result<(DocumentMut, bool)> {
    if !path.exists() {
        return Ok((DocumentMut::new(), false));
    }
    let text = fs::read_to_string(path)?;
    match text.trim_start_matches('\u{feff}').parse::<DocumentMut>() {
        Ok(document) => Ok((document, false)),
        Err(_) => Ok((DocumentMut::new(), true)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writers::restore_latest_backup;

    // Relay-mode write with the default relay values.
    fn wp(path: &PathBuf, secret: &str) -> WriteReport {
        write_provider(
            path,
            secret,
            "https://quota-cpa.codeprism.tech",
            "gpt-5.6-sol",
            "KeyBridge",
        )
        .unwrap()
    }

    const EXISTING: &str = r#"# user comment survives
model = "gpt-5.6-sol"
model_provider = "cliproxyapi"

[model_providers.cliproxyapi]
name = "cliproxyapi"
base_url = "http://127.0.0.1:18317/v1"
wire_api = "responses"

[projects."/Users/jason/work"]
trust_level = "trusted"

[mcp_servers.slack]
command = "slack-mcp"

[features]
shell_tool = true
"#;

    #[test]
    fn upsert_preserves_projects_mcp_and_comments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, EXISTING).unwrap();

        wp(&path, "sk-cpa-test1234");
        let text = fs::read_to_string(&path).unwrap();
        let document: DocumentMut = text.parse().unwrap();

        assert!(text.contains("# user comment survives"));
        assert_eq!(
            document["projects"]["/Users/jason/work"]["trust_level"].as_str(),
            Some("trusted")
        );
        assert_eq!(
            document["mcp_servers"]["slack"]["command"].as_str(),
            Some("slack-mcp")
        );
        assert_eq!(document["features"]["shell_tool"].as_bool(), Some(true));
        assert_eq!(document["model_provider"].as_str(), Some(PROVIDER_ID));
        assert!(document.get("supports_websockets").is_none());
        assert_eq!(
            document["model_providers"][PROVIDER_ID]["supports_websockets"].as_bool(),
            Some(false)
        );
        assert!(document["model_providers"][PROVIDER_ID]
            .get("requires_openai_auth")
            .is_none());
        assert_eq!(
            document["model_providers"][PROVIDER_ID]["base_url"].as_str(),
            Some("https://quota-cpa.codeprism.tech/v1")
        );
        assert_eq!(
            document["model_providers"]["cliproxyapi"]["name"].as_str(),
            Some("cliproxyapi")
        );
    }

    #[test]
    fn corrupt_toml_is_backed_up_and_recreated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "model = [unclosed").unwrap();

        let report = wp(&path, "sk-cpa-x");
        assert!(report.recreated);
        assert!(report.backup_path.is_some());
        let document: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(document["model_provider"].as_str(), Some(PROVIDER_ID));
    }

    #[test]
    fn missing_file_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        let report = wp(&path, "sk-cpa-x");
        assert!(!report.recreated);
        assert!(path.exists());
    }

    #[test]
    fn revert_restores_previous_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, EXISTING).unwrap();

        wp(&path, "sk-cpa-test1234");
        restore_latest_backup(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), EXISTING);
    }

    #[test]
    fn idempotent_reconfigure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, EXISTING).unwrap();

        wp(&path, "sk-cpa-same");
        let first = fs::read_to_string(&path).unwrap();
        wp(&path, "sk-cpa-same");
        let second = fs::read_to_string(&path).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn third_party_provider_writes_base_model_name_and_inline_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, EXISTING).unwrap();

        write_provider(
            &path,
            "sk-y5rZaH9e",
            "https://api.iter-loop.com",
            "gpt-5.6-sol",
            "IterLoop API",
        )
        .unwrap();
        let document: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();

        assert_eq!(document["model"].as_str(), Some("gpt-5.6-sol"));
        assert_eq!(document["model_provider"].as_str(), Some(PROVIDER_ID));
        let provider = &document["model_providers"][PROVIDER_ID];
        assert_eq!(provider["name"].as_str(), Some("IterLoop API"));
        assert_eq!(
            provider["base_url"].as_str(),
            Some("https://api.iter-loop.com/v1")
        );
        assert_eq!(provider["wire_api"].as_str(), Some("responses"));
        assert_eq!(provider["supports_websockets"].as_bool(), Some(false));
        assert!(provider.get("requires_openai_auth").is_none());
        assert_eq!(
            provider["experimental_bearer_token"].as_str(),
            Some("sk-y5rZaH9e")
        );
        // Existing user config preserved.
        assert_eq!(
            document["projects"]["/Users/jason/work"]["trust_level"].as_str(),
            Some("trusted")
        );
        // The written base URL normalizes back to the host root.
        assert_eq!(
            crate::remotecfg::normalize_base_url(provider["base_url"].as_str().unwrap()),
            "https://api.iter-loop.com"
        );
    }

    #[test]
    fn third_party_base_url_gets_single_v1() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        // Caller passes host-root; writer appends exactly one /v1.
        write_provider(&path, "sk-x", "https://api.example.com", "m", "Example").unwrap();
        let document: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(
            document["model_providers"][PROVIDER_ID]["base_url"].as_str(),
            Some("https://api.example.com/v1")
        );
    }

    #[test]
    fn reasoning_effort_set_and_remove_preserves_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, EXISTING).unwrap();

        set_root_key(&path, "model_reasoning_effort", Some(value("xhigh"))).unwrap();
        let document: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(document["model_reasoning_effort"].as_str(), Some("xhigh"));
        // Existing provider/projects/comments preserved.
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("# user comment survives"));
        assert_eq!(
            document["projects"]["/Users/jason/work"]["trust_level"].as_str(),
            Some("trusted")
        );

        set_root_key(&path, "model_reasoning_effort", None).unwrap();
        let document: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert!(document.get("model_reasoning_effort").is_none());
        assert_eq!(document["model"].as_str(), Some("gpt-5.6-sol"));
    }

    #[test]
    fn auto_update_disabled_writes_bool() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");

        set_root_key(&path, "check_for_update_on_startup", Some(value(false))).unwrap();
        let document: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(
            document["check_for_update_on_startup"].as_bool(),
            Some(false)
        );

        set_root_key(&path, "check_for_update_on_startup", None).unwrap();
        let document: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert!(document.get("check_for_update_on_startup").is_none());
    }

    #[test]
    fn advanced_backs_up_pristine_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, EXISTING).unwrap();

        let first = set_root_key(&path, "model_reasoning_effort", Some(value("xhigh"))).unwrap();
        assert!(first.backup_path.is_some());
        let second =
            set_root_key(&path, "check_for_update_on_startup", Some(value(false))).unwrap();
        assert!(second.backup_path.is_none());
    }

    #[test]
    fn advanced_backs_up_user_authored_effort() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        // A user who set model_reasoning_effort themselves, no keybridge provider.
        fs::write(&path, "model_reasoning_effort = \"high\"\n").unwrap();

        let report = set_root_key(&path, "model_reasoning_effort", Some(value("xhigh"))).unwrap();
        assert!(report.backup_path.is_some(), "must back up user's own value");
        restore_latest_backup(&path).unwrap();
        let document: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        assert_eq!(document["model_reasoning_effort"].as_str(), Some("high"));
    }

    #[test]
    fn remove_on_missing_file_is_noop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let report = set_root_key(&path, "model_reasoning_effort", None).unwrap();
        assert!(report.backup_path.is_none());
        assert!(!path.exists(), "must not conjure config.toml just to remove a key");
    }

    // End-to-end against a real provider hand-out: parse the README named by
    // KB_E2E_README, then write the parsed provider to a temp config.toml.
    // Skipped (trivially passes) when the env var is unset, so CI never
    // depends on a local file.
    #[test]
    fn e2e_readme_paste_produces_working_config() {
        let Some(readme_path) = std::env::var_os("KB_E2E_README") else {
            return;
        };
        let raw = fs::read_to_string(readme_path).unwrap();
        let extraction = crate::keyparse::extract_key(&raw);
        let key = extraction.key.expect("key found in README");
        let bundle = extraction.bundle;
        let base = bundle.base_url.expect("base URL found in README");
        let model = bundle.default_model.expect("default model found in README");

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        write_provider(
            &path,
            &key,
            &base,
            &model,
            bundle.provider_name.as_deref().unwrap_or("Provider"),
        )
        .unwrap();

        let document: DocumentMut = fs::read_to_string(&path).unwrap().parse().unwrap();
        let provider = &document["model_providers"][PROVIDER_ID];
        assert_eq!(document["model"].as_str(), Some(model.as_str()));
        assert_eq!(document["model_provider"].as_str(), Some(PROVIDER_ID));
        assert_eq!(
            provider["base_url"].as_str(),
            Some(format!("{base}/v1").as_str())
        );
        assert_eq!(provider["wire_api"].as_str(), Some("responses"));
        assert_eq!(
            provider["experimental_bearer_token"].as_str(),
            Some(key.as_str())
        );
        eprintln!("e2e config written:\n{}", fs::read_to_string(&path).unwrap());
    }
}
