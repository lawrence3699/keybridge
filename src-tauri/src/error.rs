use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum KeyBridgeError {
    #[error("{0}")]
    Message(String),
    #[error("文件操作失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("配置格式错误：{0}")]
    Json(#[from] serde_json::Error),
    #[error("网络请求失败：{0}")]
    Http(#[from] reqwest::Error),
    #[error("系统钥匙串操作失败：{0}")]
    Keyring(#[from] keyring::Error),
}

impl Serialize for KeyBridgeError {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type Result<T> = std::result::Result<T, KeyBridgeError>;
