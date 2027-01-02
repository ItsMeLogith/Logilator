//! Demo keys live in the system keychain (Windows Credential Manager), never
//! in the app's settings files.

use crate::{Keys, Venue};

const USER: &str = "api";

fn entry(venue: Venue) -> Result<keyring::Entry, String> {
    let service = match venue {
        Venue::Bybit => "project2.bybit-demo",
        Venue::Okx => "project2.okx-demo",
    };
    keyring::Entry::new(service, USER).map_err(|e| format!("Keychain unavailable: {e}"))
}

pub fn load(venue: Venue) -> Option<Keys> {
    let stored = entry(venue).ok()?.get_password().ok()?;
    let mut lines = stored.split('\n');
    Some(Keys {
        key: lines.next()?.to_string(),
        secret: lines.next()?.to_string(),
        passphrase: lines.next().unwrap_or_default().to_string(),
    })
}

pub fn save(venue: Venue, keys: &Keys) -> Result<(), String> {
    entry(venue)?
        .set_password(&format!(
            "{}\n{}\n{}",
            keys.key, keys.secret, keys.passphrase
        ))
        .map_err(|e| format!("Could not save to the keychain: {e}"))
}

pub fn delete(venue: Venue) -> Result<(), String> {
    match entry(venue)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Could not remove the key: {e}")),
    }
}
