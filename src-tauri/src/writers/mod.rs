pub mod claude;
pub mod codex;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use chrono::Utc;
use serde::Serialize;

use crate::error::{KeyBridgeError, Result};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteReport {
    pub path: String,
    pub backup_path: Option<String>,
    /// Set when the previous file could not be parsed; it was backed up and
    /// replaced with a fresh config.
    pub recreated: bool,
}

fn backup_dir(path: &Path) -> PathBuf {
    path.parent()
        .unwrap_or_else(|| Path::new("."))
        .join("keybridge-backups")
}

pub fn backup_file(path: &Path) -> Result<Option<PathBuf>> {
    if !path.exists() {
        return Ok(None);
    }
    let filename = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("config");
    let dir = backup_dir(path);
    fs::create_dir_all(&dir)?;
    let backup = dir.join(format!(
        "{}-{}.bak",
        filename,
        Utc::now().format("%Y%m%d-%H%M%S%3f")
    ));
    fs::copy(path, &backup)?;
    restrict_permissions(&backup);
    Ok(Some(backup))
}

/// Write via a uniquely-named temp file in the same directory (created 0600
/// on Unix so the token is never world-readable), then rename over the
/// target — `std::fs::rename` replaces existing files atomically on both
/// Unix and Windows, so a crash can never leave a half-written config.
pub fn atomic_write(path: &Path, contents: &str) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(
        ".{}.kb-tmp-{}-{}",
        path.file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("config"),
        std::process::id(),
        TMP_COUNTER.fetch_add(1, Ordering::Relaxed),
    ));

    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
    }
    #[cfg(not(unix))]
    fs::write(&temporary, contents)?;

    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error.into());
    }
    Ok(())
}

/// Restore the newest backup for the given config file. Returns the backup
/// that was restored.
pub fn restore_latest_backup(path: &Path) -> Result<PathBuf> {
    let dir = backup_dir(path);
    let filename = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("config");
    let mut backups: Vec<PathBuf> = fs::read_dir(&dir)
        .map_err(|_| KeyBridgeError::Message("没有可用的备份".to_string()))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|candidate| {
            candidate
                .file_name()
                .and_then(|value| value.to_str())
                .map(|name| name.starts_with(filename) && name.ends_with(".bak"))
                .unwrap_or(false)
        })
        .collect();
    backups.sort();
    let latest = backups
        .pop()
        .ok_or_else(|| KeyBridgeError::Message("没有可用的备份".to_string()))?;
    let contents = fs::read_to_string(&latest)?;
    atomic_write(path, &contents)?;
    Ok(latest)
}

pub fn has_backup(path: &Path) -> bool {
    let dir = backup_dir(path);
    let filename = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("config");
    fs::read_dir(&dir)
        .map(|entries| {
            entries.flatten().any(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .map(|name| name.starts_with(filename) && name.ends_with(".bak"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

/// Delete every KeyBridge backup of this config file — backups made after
/// the first configure contain the bearer token in plaintext, so removing
/// the key must remove them too.
pub fn purge_backups(path: &Path) {
    let dir = backup_dir(path);
    let filename = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("config");
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let candidate = entry.path();
            let matches = candidate
                .file_name()
                .and_then(|value| value.to_str())
                .map(|name| name.starts_with(filename) && name.ends_with(".bak"))
                .unwrap_or(false);
            if matches {
                let _ = fs::remove_file(&candidate);
            }
        }
        let _ = fs::remove_dir(&dir);
    }
}

/// 0600 on Unix; on Windows the default user-profile ACLs already restrict
/// %USERPROFILE% to the user, SYSTEM, and Administrators, so this is a no-op.
pub fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_and_backup_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("settings.json");

        atomic_write(&target, "{\"a\":1}").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\"a\":1}");

        let backup = backup_file(&target).unwrap().unwrap();
        assert!(backup.exists());

        atomic_write(&target, "{\"a\":2}").unwrap();
        let restored = restore_latest_backup(&target).unwrap();
        assert_eq!(restored, backup);
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\"a\":1}");
    }

    #[test]
    fn restore_without_backups_errors() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("settings.json");
        assert!(restore_latest_backup(&target).is_err());
    }

    #[test]
    fn purge_removes_all_backups() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("settings.json");
        atomic_write(&target, "{}").unwrap();
        backup_file(&target).unwrap();
        backup_file(&target).unwrap();

        purge_backups(&target);
        assert!(!backup_dir(&target).exists());
    }

    #[cfg(unix)]
    #[test]
    fn written_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("settings.json");
        atomic_write(&target, "{\"secret\":1}").unwrap();
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let backup = backup_file(&target).unwrap().unwrap();
        let mode = fs::metadata(&backup).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn no_temp_files_left_behind() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("settings.json");
        atomic_write(&target, "{}").unwrap();
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains("kb-tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }
}
