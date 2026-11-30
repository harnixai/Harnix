//! The publishers the person running this process trusted from the installer (`user-trust.json`
//! in this extension's data directory): a table of `{publisher, key}`, each added by the person's
//! own consent when installing a file whose signature is true and whose publisher nobody else
//! vouches for, and revoked from the settings.
//!
//! It is read by every admission of a package (`State::admission`), so a revoked publisher's
//! packages do not start again. What it grants is a store's tier — the interface in frames, an
//! agent package without what only a trusted publisher may carry — and never the profile's
//! `trusted` (`harnix_pkg::signature::Keys::user`). It is not the profile's
//! `[ext.packages.trusted_publishers]`, which the person cannot change from the interface.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use harnix_pkg::signature::PublicKey;
use serde::{Deserialize, Serialize};

use crate::lock;

/// The file, in this extension's data directory.
pub(crate) const FILE: &str = "user-trust.json";

/// One trusted publisher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub publisher: String,
    /// The publisher's key, hex.
    pub key: String,
    /// When the person trusted it, epoch milliseconds.
    pub at_ms: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Table {
    #[serde(default)]
    trusted: Vec<Entry>,
}

/// The table, kept in memory and written whole on every change.
pub(crate) struct UserTrust {
    path: PathBuf,
    entries: Mutex<Vec<Entry>>,
}

impl UserTrust {
    /// The table in `dir`. A file that is missing is an empty table; one that does not read is
    /// too — and is said so, since an empty table trusts nobody, which is the safe way to be wrong.
    pub(crate) fn open(dir: &std::path::Path) -> Self {
        let path = dir.join(FILE);
        let entries = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<Table>(&text) {
                Ok(table) => table.trusted.into_iter().filter(|e| PublicKey::parse(&e.key).is_ok()).collect(),
                Err(e) => {
                    tracing::warn!(path = %path.display(), error = %e, "the user's trust table does not read; it trusts nobody");
                    Vec::new()
                }
            },
            Err(_) => Vec::new(),
        };
        Self { path, entries: Mutex::new(entries) }
    }

    /// The trusted keys, by publisher: what admission verifies with.
    pub(crate) fn keys(&self) -> BTreeMap<String, Vec<PublicKey>> {
        let mut out: BTreeMap<String, Vec<PublicKey>> = BTreeMap::new();
        for e in lock(&self.entries).iter() {
            if let Ok(key) = PublicKey::parse(&e.key) {
                out.entry(e.publisher.clone()).or_default().push(key);
            }
        }
        out
    }

    pub(crate) fn list(&self) -> Vec<Entry> {
        lock(&self.entries).clone()
    }

    /// Trust `publisher`'s `key`; whether it was not trusted already. Written before it counts.
    pub(crate) fn add(&self, publisher: &str, key: &PublicKey, at_ms: u64) -> Result<bool, String> {
        let mut entries = lock(&self.entries);
        if entries.iter().any(|e| e.publisher == publisher && e.key == key.hex()) {
            return Ok(false);
        }
        let mut next = entries.clone();
        next.push(Entry { publisher: publisher.to_string(), key: key.hex(), at_ms });
        self.write(&next)?;
        *entries = next;
        Ok(true)
    }

    /// Stop trusting `publisher`'s `key`; whether it was trusted.
    pub(crate) fn remove(&self, publisher: &str, key: &str) -> Result<bool, String> {
        let mut entries = lock(&self.entries);
        let next: Vec<Entry> = entries.iter().filter(|e| !(e.publisher == publisher && e.key == key)).cloned().collect();
        if next.len() == entries.len() {
            return Ok(false);
        }
        self.write(&next)?;
        *entries = next;
        Ok(true)
    }

    fn write(&self, entries: &[Entry]) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = serde_json::to_vec_pretty(&Table { trusted: entries.to_vec() }).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> PublicKey {
        PublicKey([n; 32])
    }

    #[test]
    fn a_publisher_is_trusted_until_the_person_revokes_it_and_the_table_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let table = UserTrust::open(dir.path());
        assert!(table.keys().is_empty());
        assert!(table.add("acme", &key(1), 5).unwrap());
        assert!(!table.add("acme", &key(1), 6).unwrap(), "once");
        assert!(table.add("acme", &key(2), 7).unwrap(), "a second key of the publisher is a second entry");
        assert_eq!(table.keys()["acme"], [key(1), key(2)]);
        // A new process reads what the last one wrote.
        let again = UserTrust::open(dir.path());
        assert_eq!(again.list().iter().map(|e| (e.publisher.as_str(), e.at_ms)).collect::<Vec<_>>(), [("acme", 5), ("acme", 7)]);
        assert!(again.remove("acme", &key(1).hex()).unwrap());
        assert!(!again.remove("acme", &key(1).hex()).unwrap());
        assert_eq!(UserTrust::open(dir.path()).keys()["acme"], [key(2)]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(FILE)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn a_table_that_does_not_read_trusts_nobody() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "{ not json").unwrap();
        assert!(UserTrust::open(dir.path()).keys().is_empty());
        std::fs::write(dir.path().join(FILE), r#"{"trusted": [{"publisher": "acme", "key": "zz", "at_ms": 1}]}"#).unwrap();
        assert!(UserTrust::open(dir.path()).keys().is_empty(), "a key that is not one is not trusted");
    }
}
