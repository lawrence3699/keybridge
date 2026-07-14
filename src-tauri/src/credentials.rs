use keyring::Entry;

use crate::error::Result;

const SERVICE: &str = "io.keybridge.desktop";
const ACCOUNT: &str = "relay_api_key";

pub fn set(secret: &str) -> Result<()> {
    Entry::new(SERVICE, ACCOUNT)?.set_password(secret)?;
    Ok(())
}

pub fn get() -> Result<Option<String>> {
    match Entry::new(SERVICE, ACCOUNT)?.get_password() {
        Ok(secret) => Ok(Some(secret)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn delete() -> Result<()> {
    let entry = Entry::new(SERVICE, ACCOUNT)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub fn key_hint(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 10 {
        return "••••••••".to_string();
    }
    let prefix: String = chars.iter().take(6).collect();
    let suffix: String = chars.iter().rev().take(4).rev().collect();
    format!("{prefix}…{suffix}")
}
