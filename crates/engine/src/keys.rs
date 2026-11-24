//! The model providers' keys: kept by Harnix, never in the engine's settings files.
//!
//! The engine reads a provider's key from the variable its `api_key_env` names, and failing that
//! asks its host. This is what it asks: one store for the whole product, keyed by provider id, so
//! every instance this product runs — and every daemon it spawns, handed the store's place — finds
//! the key the settings page saved. On macOS it is the login keychain; elsewhere a file only its
//! owner can read (0600), beside the product's state. A profile can choose the file on macOS too.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use agix::contracts::credentials::{CredentialSource, Secret};
use agix::settings::ProviderConfig;
use harnix_contract::sync::lock;

/// Where a store keeps its keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyPlace {
    /// A JSON file, readable only by its owner.
    File(PathBuf),
    /// The login keychain, one generic password per provider under `service`.
    Keychain { service: String },
}

impl KeyPlace {
    /// What a product keeps its keys in by default: the keychain on macOS, under the product's
    /// name; a file in `state` elsewhere.
    pub fn default_for(state: &Path, product: &str) -> Self {
        if cfg!(target_os = "macos") {
            KeyPlace::Keychain { service: format!("{product} model providers") }
        } else {
            KeyPlace::File(state.join("provider-keys.json"))
        }
    }

    /// As a spawned daemon is told it on its command line: `file:<path>` or `keychain:<service>`.
    pub fn to_arg(&self) -> String {
        match self {
            KeyPlace::File(path) => format!("file:{}", path.display()),
            KeyPlace::Keychain { service } => format!("keychain:{service}"),
        }
    }

    pub fn from_arg(arg: &str) -> Result<Self, String> {
        match arg.split_once(':') {
            Some(("file", path)) if !path.is_empty() => Ok(KeyPlace::File(PathBuf::from(path))),
            Some(("keychain", service)) if !service.is_empty() => Ok(KeyPlace::Keychain { service: service.to_string() }),
            _ => Err(format!("`{arg}`: give file:<path> or keychain:<service>")),
        }
    }
}

/// The providers' keys.
pub struct ProviderKeys {
    place: KeyPlace,
    /// What was read, so the engine's synchronous lookups do not each open the file or the
    /// keychain. A write goes through it.
    cache: Mutex<BTreeMap<String, Option<String>>>,
}

impl ProviderKeys {
    pub fn new(place: KeyPlace) -> Arc<Self> {
        Arc::new(Self { place, cache: Mutex::new(BTreeMap::new()) })
    }

    pub fn place(&self) -> &KeyPlace {
        &self.place
    }

    /// The key saved for `provider`, if any.
    pub fn get(&self, provider: &str) -> Result<Option<String>, String> {
        if let Some(known) = lock(&self.cache).get(provider) {
            return Ok(known.clone());
        }
        let read = match &self.place {
            KeyPlace::File(path) => read_file(path)?.remove(provider),
            KeyPlace::Keychain { service } => keychain::get(service, provider)?,
        };
        lock(&self.cache).insert(provider.to_string(), read.clone());
        Ok(read)
    }

    /// Save `key` for `provider`, or with `None` forget it.
    pub fn set(&self, provider: &str, key: Option<&str>) -> Result<(), String> {
        let key = key.map(str::trim).filter(|k| !k.is_empty());
        match &self.place {
            KeyPlace::File(path) => {
                let mut keys = read_file(path)?;
                match key {
                    Some(key) => keys.insert(provider.to_string(), key.to_string()),
                    None => keys.remove(provider),
                };
                write_file(path, &keys)?;
            }
            KeyPlace::Keychain { service } => match key {
                Some(key) => keychain::set(service, provider, key)?,
                None => keychain::remove(service, provider)?,
            },
        }
        lock(&self.cache).insert(provider.to_string(), key.map(str::to_string));
        Ok(())
    }

    /// Whether a key is saved for `provider`: what the settings page shows, never the key.
    pub fn present(&self, provider: &str) -> bool {
        self.get(provider).ok().flatten().is_some()
    }

    /// Forget what was read: another process (the settings page of another instance) may have
    /// written since.
    pub fn refresh(&self) {
        lock(&self.cache).clear();
    }

    /// The engine's view of the store: what it asks for a provider's key.
    pub fn source(self: &Arc<Self>) -> agix::embed::HostCredentials {
        agix::embed::HostCredentials(Arc::new(Source(self.clone())))
    }
}

/// Where it keeps them, never what.
impl std::fmt::Debug for ProviderKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderKeys").field("place", &self.place).finish_non_exhaustive()
    }
}

struct Source(Arc<ProviderKeys>);

impl CredentialSource for Source {
    fn api_key(&self, provider_id: &str, _config: &ProviderConfig) -> Result<Secret, String> {
        match self.0.get(provider_id)? {
            Some(key) => Ok(Secret::new(key)),
            None => Err("no key saved in Harnix's settings".to_string()),
        }
    }
}

fn read_file(path: &Path) -> Result<BTreeMap<String, String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn write_file(path: &Path, keys: &BTreeMap<String, String>) -> Result<(), String> {
    let value = serde_json::to_value(keys).map_err(|e| e.to_string())?;
    crate::tiers::write_private(path, &value).map_err(|e| format!("{}: {e}", path.display()))
}

/// The login keychain, through `security`: no library linked, and the item's access list is the
/// tool's, so neither this binary's signature nor its path decides who reads it.
mod keychain {
    use std::process::Command;

    /// `security`'s exit status when there is no such item.
    const NOT_FOUND: i32 = 44;

    fn run(args: &[&str]) -> Result<std::process::Output, String> {
        Command::new("/usr/bin/security").args(args).output().map_err(|e| format!("the keychain: {e}"))
    }

    pub(super) fn get(service: &str, account: &str) -> Result<Option<String>, String> {
        let out = run(&["find-generic-password", "-s", service, "-a", account, "-w"])?;
        match out.status.code() {
            Some(0) => {
                let key = String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string();
                Ok(Some(key).filter(|k| !k.is_empty()))
            }
            Some(NOT_FOUND) => Ok(None),
            _ => Err(format!("the keychain: {}", String::from_utf8_lossy(&out.stderr).trim())),
        }
    }

    pub(super) fn set(service: &str, account: &str, key: &str) -> Result<(), String> {
        // `-U` updates the item when there is one.
        let out = run(&["add-generic-password", "-U", "-s", service, "-a", account, "-w", key])?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!("the keychain: {}", String::from_utf8_lossy(&out.stderr).trim()))
        }
    }

    pub(super) fn remove(service: &str, account: &str) -> Result<(), String> {
        let out = run(&["delete-generic-password", "-s", service, "-a", account])?;
        match out.status.code() {
            Some(0) | Some(NOT_FOUND) => Ok(()),
            _ => Err(format!("the keychain: {}", String::from_utf8_lossy(&out.stderr).trim())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_saved_in_the_file_is_read_back_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys.json");
        let keys = ProviderKeys::new(KeyPlace::File(path.clone()));
        assert_eq!(keys.get("acme").unwrap(), None);
        keys.set("acme", Some(" sk-1 ")).unwrap();
        assert_eq!(keys.get("acme").unwrap().as_deref(), Some("sk-1"));
        // Another process reading the same file sees it.
        let other = ProviderKeys::new(KeyPlace::File(path.clone()));
        assert!(other.present("acme"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        keys.set("acme", Some("  ")).unwrap();
        assert!(!keys.present("acme"));
        other.refresh();
        assert!(!other.present("acme"));
    }

    #[test]
    fn the_place_goes_through_a_command_line_and_back() {
        for place in [KeyPlace::File("/tmp/k.json".into()), KeyPlace::Keychain { service: "Harnix model providers".into() }] {
            assert_eq!(KeyPlace::from_arg(&place.to_arg()).unwrap(), place);
        }
        assert!(KeyPlace::from_arg("vault:x").is_err());
    }
}
