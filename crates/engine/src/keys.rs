//! The model providers' keys: kept by Harnix, never in the engine's settings files.
//!
//! The engine reads a provider's key from the variable its `api_key_env` names, and failing that
//! asks its host. This is what it asks: one store for the whole product, keyed by provider id, so
//! every instance this product runs — and every daemon it spawns, handed the store's place — finds
//! the key the settings page saved. On macOS it is the login keychain; elsewhere a file only its
//! owner can read (0600), beside the product's state. A profile can choose the file on macOS too.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;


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

/// The providers' keys. Read where they are each time: the engine asks only when it builds a
/// provider's client — at its start, and on a reload — and another process (a spawned daemon, the
/// settings page of another instance) may have written since.
pub struct ProviderKeys {
    place: KeyPlace,
}

impl ProviderKeys {
    pub fn new(place: KeyPlace) -> Arc<Self> {
        Arc::new(Self { place })
    }

    pub fn place(&self) -> &KeyPlace {
        &self.place
    }

    /// The key saved for `provider`, if any.
    pub fn get(&self, provider: &str) -> Result<Option<String>, String> {
        match &self.place {
            KeyPlace::File(path) => Ok(read_file(path)?.remove(provider)),
            KeyPlace::Keychain { service } => keychain::get(service, provider),
        }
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
        Ok(())
    }

    /// Whether a key is saved for `provider`: what the settings page shows, never the key.
    pub fn present(&self, provider: &str) -> bool {
        self.get(provider).ok().flatten().is_some()
    }
}

/// What an engine asks for a provider's key its variable does not give: the product's store, or,
/// in an extension's process, the product over that process's wire.
pub trait KeyLookup: Send + Sync + std::fmt::Debug {
    fn key(&self, provider: &str) -> Result<Option<String>, String>;

    /// The key of `provider` for the requests its client sends to `endpoint`: what the engine
    /// asks, as it builds that client. The product's own store gives it wherever it goes; an
    /// extension's process only for the endpoint the product holds its engine to.
    fn key_at(&self, provider: &str, endpoint: &ProviderEndpoint) -> Result<Option<String>, String> {
        let _ = endpoint;
        self.key(provider)
    }
}

/// Where a provider's key goes with its requests: the protocol, the vendor and the address. Two
/// definitions of one provider with the same endpoint send its key to the same place, whatever
/// else (models, tiers, quota) they say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderEndpoint {
    pub api: String,
    pub vendor: String,
    pub base_url: Option<String>,
}

impl ProviderEndpoint {
    /// A `providers` entry of a settings file, read as the engine reads one; `None` for one it
    /// does not read.
    pub fn of(entry: &serde_json::Value) -> Option<Self> {
        let config: agix::settings::ProviderConfig = serde_json::from_value(entry.clone()).ok()?;
        Some(Self::of_config(&config))
    }

    /// A provider as the engine has it.
    pub fn of_config(config: &agix::settings::ProviderConfig) -> Self {
        let vendor = serde_json::to_value(config.vendor).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        // The engine's default protocol, as its settings say: no `api` is Anthropic's.
        let api = config.api.clone().unwrap_or_else(|| "anthropic".to_string());
        Self { api, vendor, base_url: config.base_url.clone() }
    }
}

impl KeyLookup for ProviderKeys {
    fn key(&self, provider: &str) -> Result<Option<String>, String> {
        self.get(provider)
    }
}

/// Where it keeps them, never what.
impl std::fmt::Debug for ProviderKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProviderKeys").field("place", &self.place).finish_non_exhaustive()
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
    use std::io::Read;
    use std::path::Path;
    use std::process::{Command, Output, Stdio};
    use std::time::{Duration, Instant};

    /// `security`'s exit status when there is no such item.
    const NOT_FOUND: i32 = 44;

    /// How long `security` may take. With no login keychain it waits for ever; a locked one asks
    /// the person to unlock it, which takes a moment, not minutes.
    const WAIT: Duration = Duration::from_secs(30);

    fn run(args: &[&str]) -> Result<Output, String> {
        run_bounded(Path::new("/usr/bin/security"), args, WAIT)
    }

    /// `program` with `args`, its standard input closed, given `wait` to finish: past that it is
    /// killed and the answer is why.
    pub(super) fn run_bounded(program: &Path, args: &[&str], wait: Duration) -> Result<Output, String> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("the keychain: {e}"))?;
        // Drained as it writes, so a long answer cannot keep it from finishing.
        let drain = |pipe: Option<Box<dyn Read + Send>>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                bytes
            })
        };
        let stdout = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let stderr = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
        let deadline = Instant::now() + wait;
        let status = loop {
            match child.try_wait().map_err(|e| format!("the keychain: {e}"))? {
                Some(status) => break status,
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "the keychain: `{}` gave no answer in {} s — is there a login keychain, and is it unlocked?",
                        program.display(),
                        wait.as_secs_f32()
                    ));
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        Ok(Output { status, stdout: stdout.join().unwrap_or_default(), stderr: stderr.join().unwrap_or_default() })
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
        assert!(!other.present("acme"));
    }

    #[test]
    fn the_place_goes_through_a_command_line_and_back() {
        for place in [KeyPlace::File("/tmp/k.json".into()), KeyPlace::Keychain { service: "Harnix model providers".into() }] {
            assert_eq!(KeyPlace::from_arg(&place.to_arg()).unwrap(), place);
        }
        assert!(KeyPlace::from_arg("vault:x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_keychain_tool_that_does_not_answer_is_stopped_and_says_so() {
        use std::path::Path;
        use std::time::{Duration, Instant};

        let started = Instant::now();
        let err = keychain::run_bounded(Path::new("/bin/sleep"), &["30"], Duration::from_millis(200)).unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        assert!(err.contains("gave no answer in 0.2 s") && err.contains("login keychain"), "{err}");

        let out = keychain::run_bounded(Path::new("/bin/echo"), &["sk-1"], Duration::from_secs(5)).unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, b"sk-1\n");
    }
}
