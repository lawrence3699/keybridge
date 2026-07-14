use std::{fs, path::PathBuf, sync::RwLock};

use directories::ProjectDirs;

use crate::{
    error::{KeyBridgeError, Result},
    models::AppConfig,
};

pub struct ConfigStore {
    path: PathBuf,
    inner: RwLock<AppConfig>,
}

impl ConfigStore {
    pub fn load() -> Result<Self> {
        let project_dirs = ProjectDirs::from("io", "KeyBridge", "KeyBridge")
            .ok_or_else(|| KeyBridgeError::Message("无法确定应用数据目录".to_string()))?;
        let directory = project_dirs.config_dir();
        fs::create_dir_all(directory)?;
        let path = directory.join("config.json");

        let mut config = if path.exists() {
            serde_json::from_slice::<AppConfig>(&fs::read(&path)?)?
        } else {
            AppConfig::default()
        };

        if config.gateway.local_token.is_empty() {
            config.gateway.local_token = uuid::Uuid::new_v4().to_string();
        }

        let store = Self {
            path,
            inner: RwLock::new(config),
        };
        store.persist()?;
        Ok(store)
    }

    pub fn snapshot(&self) -> AppConfig {
        self.inner
            .read()
            .expect("KeyBridge config lock poisoned")
            .clone()
    }

    pub fn update<T>(&self, updater: impl FnOnce(&mut AppConfig) -> Result<T>) -> Result<T> {
        let result = {
            let mut config = self.inner.write().expect("KeyBridge config lock poisoned");
            updater(&mut config)?
        };
        self.persist()?;
        Ok(result)
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    fn persist(&self) -> Result<()> {
        let config = self.inner.read().expect("KeyBridge config lock poisoned");
        let bytes = serde_json::to_vec_pretty(&*config)?;
        let temporary = self.path.with_extension("json.tmp");
        fs::write(&temporary, bytes)?;

        #[cfg(target_os = "windows")]
        if self.path.exists() {
            fs::remove_file(&self.path)?;
        }

        fs::rename(temporary, &self.path)?;
        Ok(())
    }
}
