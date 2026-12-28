//! API keys. A key lives only in the system keychain. `ai.json` keeps its last characters and
//! the models it opens, so that showing Settings doesn't ask the person to unlock the keychain.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ModelName;

const SERVICE: &str = "io.github.uncrayon.sidestone";

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedKey {
    pub hint: String,
    #[serde(default)]
    pub models: Vec<ModelName>,
}

pub struct Saved {
    path: PathBuf,
    list: BTreeMap<String, SavedKey>,
}

impl Saved {
    pub fn load(path: PathBuf) -> Saved {
        let list = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Saved { path, list }
    }

    pub fn get(&self, provider: &str) -> Option<SavedKey> {
        self.list.get(provider).cloned()
    }

    pub fn set(&mut self, provider: &str, hint: String, models: Vec<ModelName>) -> Result<(), String> {
        self.list.insert(provider.into(), SavedKey { hint, models });
        self.save()
    }

    pub fn set_models(&mut self, provider: &str, models: Vec<ModelName>) {
        if let Some(k) = self.list.get_mut(provider) {
            k.models = models;
            // Only a cache: it is read again next time if it can't be written.
            let _ = self.save();
        }
    }

    pub fn clear(&mut self, provider: &str) -> Result<(), String> {
        self.list.remove(provider);
        self.save()
    }

    fn save(&self) -> Result<(), String> {
        let write = || {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let part = self.path.with_extension("json.part");
            std::fs::write(&part, serde_json::to_vec_pretty(&self.list)?)?;
            std::fs::rename(&part, &self.path)
        };
        write().map_err(|e: std::io::Error| format!("Could not save the model settings: {e}"))
    }
}

/// "…1234". Nothing for a key too short to show a part of.
pub fn hint(key: &str) -> String {
    let n = key.chars().count();
    if n < 12 { "…".into() } else { format!("…{}", key.chars().skip(n - 4).collect::<String>()) }
}

/// The keychain can wait for the person to unlock it, so it never runs on an async thread.
async fn keychain<T: Send + 'static>(
    provider: &str,
    f: impl FnOnce(keyring::Entry) -> keyring::Result<T> + Send + 'static,
) -> Result<T, keyring::Error> {
    let provider = provider.to_string();
    match tokio::task::spawn_blocking(move || keyring::Entry::new(SERVICE, &provider).and_then(f)).await {
        Ok(r) => r,
        Err(e) => Err(keyring::Error::PlatformFailure(e.into())),
    }
}

fn explain(what: &str, e: keyring::Error) -> String {
    let why = match e {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) | keyring::Error::NoDefaultStore => {
            if cfg!(target_os = "linux") {
                "No system keychain answered. Start and unlock GNOME Keyring or KWallet, then try again.".to_string()
            } else {
                "The system keychain is locked or not available. Unlock it, then try again.".to_string()
            }
        }
        e => format!("The system keychain said: {e}"),
    };
    format!("{what} {why}")
}

pub async fn read(provider: &str) -> Result<Option<String>, String> {
    match keychain(provider, |e| e.get_password()).await {
        Ok(k) => Ok(Some(k)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(explain("Could not read the API key.", e)),
    }
}

pub async fn write(provider: &str, key: &str) -> Result<(), String> {
    let key = key.to_string();
    keychain(provider, move |e| e.set_password(&key)).await.map_err(|e| explain("The key was not saved.", e))
}

pub async fn remove(provider: &str) -> Result<(), String> {
    match keychain(provider, |e| e.delete_credential()).await {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(explain("The key was not removed.", e)),
    }
}
