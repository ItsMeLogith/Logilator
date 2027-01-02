//! Demo keys live in the system keychain (Windows Credential Manager), never
//! in the app's settings files.

use crate::{Keys, Venue};

const USER: &str = "api";

/// The second name is where test builds kept keys.
const APPS: [&str; 2] = ["logilator", "project2"];

fn entry(app: &str, venue: Venue) -> Result<keyring::Entry, String> {
    let name = match venue {
        Venue::Bybit => "bybit-demo",
        Venue::Okx => "okx-demo",
    };
    keyring::Entry::new(&format!("{app}.{name}"), USER)
        .map_err(|e| format!("Keychain unavailable: {e}"))
}

pub fn load(venue: Venue) -> Option<Keys> {
    let stored = APPS
        .iter()
        .find_map(|app| entry(app, venue).ok()?.get_password().ok())?;
    let mut lines = stored.split('\n');
    Some(Keys {
        key: lines.next()?.to_string(),
        secret: lines.next()?.to_string(),
        passphrase: lines.next().unwrap_or_default().to_string(),
    })
}

pub fn save(venue: Venue, keys: &Keys) -> Result<(), String> {
    entry(APPS[0], venue)?
        .set_password(&format!(
            "{}\n{}\n{}",
            keys.key, keys.secret, keys.passphrase
        ))
        .map_err(|e| format!("Could not save to the keychain: {e}"))
}

pub fn delete(venue: Venue) -> Result<(), String> {
    for app in APPS {
        match entry(app, venue)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => return Err(format!("Could not remove the key: {e}")),
        }
    }
    Ok(())
}
