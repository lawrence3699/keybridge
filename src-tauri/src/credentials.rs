use keyring::Entry;

use crate::error::Result;

const SERVICE: &str = "io.keybridge.desktop";

pub fn set(profile_id: &str, secret: &str) -> Result<()> {
    Entry::new(SERVICE, profile_id)?.set_password(secret)?;
    Ok(())
}

pub fn get(profile_id: &str) -> Result<String> {
    Ok(Entry::new(SERVICE, profile_id)?.get_password()?)
}

pub fn delete(profile_id: &str) -> Result<()> {
    let entry = Entry::new(SERVICE, profile_id)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub fn key_hint(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 8 {
        return "••••••••".to_string();
    }
    let prefix: String = chars.iter().take(3).collect();
    let suffix: String = chars.iter().rev().take(4).rev().collect();
    format!("{prefix}••••{suffix}")
}
