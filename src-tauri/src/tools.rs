use std::{env, path::PathBuf};

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStatus {
    pub id: String,
    pub installed: bool,
    pub configured: bool,
    pub has_backup: bool,
    pub config_path: String,
}

pub fn find_executable(name: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = env::var_os("PATH") {
        for directory in env::split_paths(&path) {
            candidates.push(directory.join(name));
            #[cfg(target_os = "windows")]
            {
                candidates.push(directory.join(format!("{name}.exe")));
                candidates.push(directory.join(format!("{name}.cmd")));
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from(format!("/opt/homebrew/bin/{name}")));
        candidates.push(PathBuf::from(format!("/usr/local/bin/{name}")));
        if let Some(base) = directories::BaseDirs::new() {
            candidates.push(base.home_dir().join(".local/bin").join(name));
        }
    }

    candidates.into_iter().find(|path| path.is_file())
}
